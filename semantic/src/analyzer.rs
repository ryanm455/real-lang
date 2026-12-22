mod aliases;
mod arrays;
mod builtins;
mod declarations;
mod enums;
mod exprs;
mod generics;
mod io;
mod types;
use errors::{Diagnostic, FileId, SimpleSpan};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use symbols::interner::Symbol;
use symbols::table::SymbolTable;
use syntax::ast::{
    BinOp, BinOpExpr, CallExpr, Expr, ExprKind, Function, GenericBounds, GenericParameter, Param,
    ParamMode, Prototype, Stmt, StmtKind, StructInstantiationExpr, UncompiledCompositeType,
};
use syntax::ty::{
    BuiltinType, CompositeId, CompositeType as SyntaxCompositeType, FunctionType, LiteralType,
    Type, TypeId, TypeKind,
};
use syntax::type_provider::{ResolvedType, TypeStorage};
use syntax::visit::{AstMut, walk_expr_mut, walk_stmt_mut};

#[derive(Clone, Copy)]
pub(super) enum Binding {
    Value(Type),
    Type(Type),
}

/// Resolve declarations and specialize templates against a shared type store.
pub struct Analyzer {
    symbol_table: SymbolTable<Binding>,
    errors: Vec<Diagnostic>,
    file_id: FileId,
    type_store: TypeStorage,
    instantiation_cache: HashMap<(Symbol, Vec<ResolvedType>), TypeId>,
    struct_templates: Vec<Stmt>,
    function_templates: HashMap<TypeId, Stmt>,
    deferred_copy_checks: Option<Vec<(Symbol, Type, SimpleSpan)>>,
    function_cache: HashMap<(TypeId, Vec<ResolvedType>), (Symbol, Type)>,
    pending_stmts: Vec<(Stmt, Option<Type>)>,
    analysis_depth: usize,
    return_type: Option<Type>,
    aliases: HashMap<TypeId, aliases::Alias>,
    active_aliases: HashSet<SimpleSpan>,
    resolving: HashSet<Symbol>,
}

impl Analyzer {
    fn lookup_type(&self, name: &Symbol) -> Option<Type> {
        match self.symbol_table.lookup(name)? {
            Binding::Type(ty) => Some(*ty),
            Binding::Value(_) => None,
        }
    }

    fn lookup_value(&self, name: &Symbol) -> Option<Type> {
        match self.symbol_table.lookup(name)? {
            Binding::Value(ty) => Some(*ty),
            Binding::Type(_) => None,
        }
    }

    pub(super) fn push_decl_err(&mut self, message: impl Into<String>, span: SimpleSpan) {
        self.errors.push(Diagnostic::error(
            span,
            format!("Invalid type declaration: {}", message.into()),
        ));
    }

    pub fn new(file_id: FileId, type_store: TypeStorage) -> Self {
        Analyzer {
            symbol_table: SymbolTable::new(),
            errors: Vec::new(),
            file_id,
            type_store,
            instantiation_cache: HashMap::new(),
            struct_templates: Vec::new(),
            function_templates: HashMap::new(),
            deferred_copy_checks: None,
            function_cache: HashMap::new(),
            pending_stmts: Vec::new(),
            analysis_depth: 0,
            return_type: None,
            aliases: HashMap::new(),
            active_aliases: HashSet::new(),
            resolving: HashSet::new(),
        }
    }

    pub fn analyze(&mut self, ast: &mut Vec<Stmt>) -> Result<(), Vec<Diagnostic>> {
        self.symbol_table.enter_scope();
        self.add_standard_library_builtins();

        self.do_analysis(ast)?;

        self.symbol_table.exit_scope();

        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(std::mem::take(&mut self.errors))
        }
    }

    fn with_scope<R>(
        &mut self,
        scope: Option<SymbolTable<Binding>>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let caller = scope.map(|scope| std::mem::replace(&mut self.symbol_table, scope));
        let result = f(self);
        if let Some(caller) = caller {
            self.symbol_table = caller;
        }
        result
    }

    fn fail_type(&mut self, message: impl Into<String>, span: SimpleSpan) -> Type {
        self.errors.push(Diagnostic::error(span, message));
        self.invalid_type(span)
    }

    fn analyze_block(
        &mut self,
        ast: &mut Vec<Stmt>,
        prototype: Option<&Prototype>,
    ) -> Result<Option<Type>, Vec<Diagnostic>> {
        self.symbol_table.enter_scope();
        let outer_return = prototype.map(|_| self.return_type);
        self.analysis_depth += 1;
        let result = (|| {
            let expected_ret = if let Some(proto) = prototype {
                self.resolve_signature(proto, None);
                self.register_prototype_args(proto);
                self.return_type = Some(proto.ty);
                Some(proto.ty)
            } else {
                None
            };
            self.extract_generic_methods(ast);
            self.register_scope_names(ast)?;
            self.capture_aliases(ast);
            ast.retain(|stmt| !self.register_template(stmt));
            for stmt in ast.iter() {
                self.register_struct_types(stmt);
            }
            self.populate_declarations(ast)?;
            for stmt in ast.iter_mut() {
                self.analyze_stmt(stmt)?;
            }
            if self.analysis_depth == 1 {
                if self.errors.is_empty()
                    && (!self.function_templates.is_empty() || !self.struct_templates.is_empty())
                {
                    self.check_generic_declarations(ast)?;
                }
                let mut rounds = 0;
                while !self.pending_stmts.is_empty() {
                    rounds += 1;
                    if rounds > 64 {
                        return Err(vec![crate::invalid(
                            self.pending_stmts[0].0.span,
                            "Generic specialization exceeded 64 nested levels",
                        )]);
                    }
                    for (mut stmt, binding) in std::mem::take(&mut self.pending_stmts) {
                        // Constructors can first appear inside a scope that has since closed.
                        if let (StmtKind::Struct(def), Some(ty)) = (&stmt.kind, binding) {
                            self.symbol_table.add_symbol(def.name, Binding::Type(ty));
                        }
                        self.analyze_stmt(&mut stmt)?;
                        ast.push(stmt);
                    }
                }
            }
            self.default_unresolved_literals(ast);
            Ok(expected_ret.and(self.return_type))
        })();
        self.analysis_depth -= 1;
        if let Some(outer) = outer_return {
            self.return_type = outer;
        }
        self.symbol_table.exit_scope();
        result
    }

    fn do_analysis(&mut self, ast: &mut Vec<Stmt>) -> Result<(), Vec<Diagnostic>> {
        self.analyze_block(ast, None).map(|_| ())
    }

    fn analyze_fn(&mut self, func: &mut Function) -> Result<(), Vec<Diagnostic>> {
        let inferred = self
            .analyze_block(&mut func.body, Some(&func.prototype))?
            .unwrap();
        if matches!(
            func.prototype.ty.get_kind(&self.type_store),
            TypeKind::Unknown
        ) {
            func.prototype.ty = if matches!(inferred.get_kind(&self.type_store), TypeKind::Unknown)
            {
                self.type_store.nil(func.prototype.ty.span)
            } else {
                inferred
            };
        }
        Ok(())
    }

    fn analyze_stmt(&mut self, stmt: &mut Stmt) -> Result<(), Vec<Diagnostic>> {
        match &mut stmt.kind {
            StmtKind::Block(body) => self.do_analysis(body)?,
            StmtKind::If { cond, body, r#else } => {
                self.analyze_expr(cond);
                self.convert_condition(cond);
                self.do_analysis(body)?;
                if !r#else.is_empty() {
                    self.do_analysis(r#else)?;
                }
            }
            StmtKind::While(cond, body) => {
                self.analyze_expr(cond);
                self.convert_condition(cond);
                self.do_analysis(body)?;
            }
            StmtKind::For {
                init,
                cond,
                inc,
                body,
            } => {
                self.symbol_table.enter_scope();
                self.register_names(init);
                self.populate_members(init);
                let result: Result<(), Vec<Diagnostic>> = (|| {
                    self.analyze_stmt(init)?;
                    self.analyze_expr(cond);
                    self.analyze_expr(inc);
                    self.convert_condition(cond);
                    self.do_analysis(body)
                })();
                self.symbol_table.exit_scope();
                result?;
            }
            StmtKind::Return(value) => {
                let Some(target) = self.return_type else {
                    return Err(vec![Diagnostic::error(
                        stmt.span,
                        "Invalid return statement: Return outside a function",
                    )]);
                };
                if matches!(target.get_kind(&self.type_store), TypeKind::Unknown) {
                    // An anonymous closure without a contextual result learns
                    // it from its first return, then checks later returns normally.
                    let inferred = if let Some(expr) = value {
                        self.analyze_defaulted(expr);
                        expr.ty
                    } else {
                        self.type_store.nil(stmt.span)
                    };
                    self.return_type = Some(inferred);
                    return Ok(());
                }
                let mismatch = if let Some(expr) = value {
                    self.analyze_expected(expr, target);
                    if matches!(expr.ty.get_kind(&self.type_store), TypeKind::Invalid)
                        || self.coerce_expr(expr, &target)
                    {
                        None
                    } else {
                        Some((
                            self.type_store.describe(expr.ty.get_kind(&self.type_store)),
                            expr.span,
                        ))
                    }
                } else if matches!(target.get_kind(&self.type_store), TypeKind::Nil) {
                    None
                } else {
                    Some(("Nil".into(), stmt.span))
                };
                if let Some((found, span)) = mismatch {
                    self.errors.push(Diagnostic::error(
                        span,
                        format!(
                            "Invalid return type: expected {}, found {found}",
                            self.type_store.describe(target.get_kind(&self.type_store)),
                        ),
                    ));
                }
            }
            StmtKind::VarDecl(name, _is_mut, ty, initializer) => {
                if let Some(expr) = initializer {
                    if matches!(expr.kind, ExprKind::Try { .. }) {
                        self.analyze_try(expr);
                        if ty.get_kind(&self.type_store) == &TypeKind::Unknown {
                            self.type_store.set(ty.get_id(), expr.ty.get_id());
                        } else {
                            self.resolve_type(ty, None);
                            self.coerce_expr_error(expr, ty);
                        }
                    } else if ty.get_kind(&self.type_store) == &TypeKind::Unknown {
                        // An unannotated binding has no expected type. Resolve its
                        // literals now so later reads see a concrete value.
                        self.analyze_defaulted(expr);
                        self.type_store.set(ty.get_id(), expr.ty.get_id());
                    } else {
                        // An explicit type was provided. Check if the initializer can be coerced.
                        self.resolve_type(ty, None);
                        self.check_expected(expr, *ty);
                        self.default_unresolved_in_expr(expr);
                    }
                } else {
                    // A declaration without an initializer must have an explicit type.
                    self.resolve_type(ty, None);
                    if ty.get_kind(&self.type_store) == &TypeKind::Unknown {
                        self.errors.push(Diagnostic::error(
                            ty.span,
                            format!("Cannot infer type for {name}"),
                        ));
                    }
                }
                self.symbol_table.add_symbol(*name, Binding::Value(*ty));
            }
            StmtKind::Fn(f) => self.analyze_fn(f)?,
            StmtKind::Struct(uncomp_composite_ty) => {
                let Some(owner) = self.lookup_type(&uncomp_composite_ty.name) else {
                    return Err(vec![Diagnostic::error(
                        stmt.span,
                        format!("Redeclaration of variable: {}", uncomp_composite_ty.name),
                    )]);
                };
                let TypeKind::Composite(cp) = *owner.get_kind(&self.type_store) else {
                    return Err(vec![Diagnostic::error(
                        stmt.span,
                        format!("Redeclaration of variable: {}", uncomp_composite_ty.name),
                    )]);
                };
                self.symbol_table.enter_scope();
                self.symbol_table
                    .add_symbol(Symbol::intern("Self"), Binding::Type(owner));
                let member_types: Vec<_> = self
                    .type_store
                    .composite(cp)
                    .types
                    .iter()
                    .map(|(&name, &ty)| (name, ty))
                    .collect();
                for (name, ty) in member_types {
                    self.symbol_table.add_symbol(name, Binding::Type(ty));
                }
                let result: Result<(), Vec<Diagnostic>> = (|| {
                    for member in &mut uncomp_composite_ty.body {
                        if !matches!(member.kind, StmtKind::Type(..)) {
                            // Field initializers run in constructors, not in an
                            // enclosing function that happens to declare the type.
                            if matches!(member.kind, StmtKind::VarDecl(..)) {
                                let outer = self.return_type.take();
                                let result = self.analyze_stmt(member);
                                self.return_type = outer;
                                result?;
                            } else {
                                self.analyze_stmt(member)?;
                            }
                        }
                    }
                    Ok(())
                })();
                self.symbol_table.exit_scope();
                result?;
                self.check_conformance(cp, stmt.span);
            }
            StmtKind::Expr(expr) => {
                if matches!(expr.kind, ExprKind::Try { .. }) {
                    self.analyze_try(expr);
                } else {
                    self.analyze_expr(expr);
                }
            }
            StmtKind::Prototype(proto) => {
                self.resolve_signature(proto, None);
            }
            StmtKind::Type(_, (name, _), params) => {
                if params.is_empty()
                    && let Some(binding) = self.lookup_type(name)
                {
                    self.resolve_alias(binding, &[], stmt.span);
                }
            }
            _ => (),
        }
        Ok(())
    }

    fn register_prototype_args(&mut self, prototype: &Prototype) {
        for param in &prototype.params {
            self.symbol_table
                .add_symbol(param.name, Binding::Value(param.ty));
        }
    }
}

pub fn analysis(
    ast: &mut Vec<Stmt>,
    file_id: FileId,
    type_store: TypeStorage,
) -> Result<TypeStorage, Vec<Diagnostic>> {
    let mut analyzer = Analyzer::new(file_id, type_store);
    analyzer.analyze(ast)?;
    Ok(analyzer.type_store)
}
