mod aliases;
mod arrays;
mod declarations;
mod enums;
mod generics;
mod io;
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

    // Resolve an operator once, using the receiver's declaration. The result
    // need not be the same type as either operand.
    fn operator(
        &mut self,
        op: &mut BinOpExpr,
        span: SimpleSpan,
    ) -> Result<Rc<FunctionType>, Diagnostic> {
        if matches!(
            op.lhs.ty.get_kind(&self.type_store),
            TypeKind::UnresolvedLiteral(_)
        ) && (matches!(
            op.rhs.ty.get_kind(&self.type_store),
            TypeKind::UnresolvedLiteral(_)
        ) || !self.coerce_expr(&mut op.lhs, &op.rhs.ty))
        {
            self.default_unresolved_in_expr(&mut op.lhs);
        }
        let symbol = Symbol::intern(&op.op.to_string());
        let kind = op.lhs.ty.get_kind(&self.type_store);
        let method = match kind {
            TypeKind::Composite(cid) => self
                .type_store
                .composite(*cid)
                .methods
                .iter()
                .find(|(name, f)| *name == symbol && !f.is_static && f.params.len() == 2)
                .map(|(_, f)| f.clone()),
            _ => None,
        }
        .ok_or_else(|| {
            let message = match kind {
                TypeKind::Composite(cid)
                    if self
                        .type_store
                        .abstract_parameters
                        .contains_key(&self.type_store.composite(*cid).name) =>
                {
                    format!(
                        "Type parameter {} has no declared requirement for `{symbol}`",
                        self.type_store.composite(*cid).name
                    )
                }
                _ => format!(
                    "Method not found in struct {}: {symbol}",
                    self.type_store.describe(kind)
                ),
            };
            Diagnostic::error(span, message)
        })?;
        for (operand, param) in [&mut op.lhs, &mut op.rhs].into_iter().zip(&method.params) {
            self.coerce_expr_error(operand, &param.ty);
        }
        Ok(method)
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
        }
    }

    fn add_builtin_type(&mut self, name: &str, ty: BuiltinType, builtin: CompositeId) -> Type {
        let ty_id = self.type_store.add(TypeKind::Builtin(ty));
        let new_ty = Type::new(ty_id, SimpleSpan::dummy(self.file_id));
        self.type_store
            .composite_mut(builtin)
            .types
            .insert(Symbol::intern(name), new_ty);
        new_ty
    }

    fn add_builtin_method(
        &mut self,
        name: &str,
        params: Vec<(&str, Type)>,
        return_type: Type,
        builtin: CompositeId,
    ) {
        let fn_ty = Rc::new(FunctionType {
            borrows_result: false,
            buffer_op: None,
            params: params
                .into_iter()
                .map(|(name, ty)| Param {
                    name: Symbol::intern(name),
                    ty,
                    mode: ParamMode::Borrow,
                })
                .collect(),
            return_type,
            is_static: true,
            is_pub: true,
            parent: Some(builtin),
            name: Symbol::intern(name),
        });
        self.type_store
            .composite_mut(builtin)
            .methods
            .push((Symbol::intern(name), fn_ty));
    }

    fn add_standard_library_builtins(&mut self) {
        let builtin_sy = Symbol::intern("Builtin");
        let builtin = self.type_store.add_composite(SyntaxCompositeType {
            cases: vec![],
            name: builtin_sy,
            fields: vec![],
            methods: vec![],
            types: HashMap::new(),
            conformances: vec![],
            template: None,
        });

        let int64_ty = self.add_builtin_type("Int64", BuiltinType::Int(64), builtin);
        let byte = self.add_builtin_type("UInt8", BuiltinType::Int(8), builtin);
        let float_ty = self.add_builtin_type("Float64", BuiltinType::Float(64), builtin);
        let bool_ty = self.add_builtin_type("Bool", BuiltinType::Bool, builtin);
        let raw_pointer = self.add_builtin_type("RawPointer", BuiltinType::RawPointer, builtin);
        let void = self.add_builtin_type("Void", BuiltinType::Void, builtin);
        self.add_io_builtins(raw_pointer, int64_ty, byte, bool_ty, builtin);

        for (name, params, result) in [
            ("byte_to_int", vec![("byte", byte)], int64_ty),
            ("int_to_byte", vec![("value", int64_ty)], byte),
            ("write_byte", vec![("byte", byte)], void),
            ("test_fail", vec![], void),
            ("int64_not", vec![("value", int64_ty)], int64_ty),
            ("int64_to_float64", vec![("value", int64_ty)], float_ty),
            ("float64_to_int64", vec![("value", float_ty)], int64_ty),
            (
                "bool_eq",
                vec![("arg1", bool_ty), ("arg2", bool_ty)],
                bool_ty,
            ),
            (
                "bool_neq",
                vec![("arg1", bool_ty), ("arg2", bool_ty)],
                bool_ty,
            ),
        ] {
            self.add_builtin_method(name, params, result, builtin);
        }

        for (prefix, param, names, result) in [
            (
                "int64",
                int64_ty,
                &[
                    "add", "sub", "mul", "div", "rem", "and", "or", "xor", "shl", "shr",
                ][..],
                int64_ty,
            ),
            (
                "int64",
                int64_ty,
                &["eq", "ne", "lt", "le", "gt", "ge"][..],
                bool_ty,
            ),
            (
                "float64",
                float_ty,
                &["add", "sub", "mul", "div"][..],
                float_ty,
            ),
            (
                "float64",
                float_ty,
                &["eq", "ne", "lt", "le", "gt", "ge"][..],
                bool_ty,
            ),
        ] {
            for name in names {
                self.add_builtin_method(
                    &format!("{prefix}_{name}"),
                    vec![("a", param), ("b", param)],
                    result,
                    builtin,
                );
            }
        }
        for name in ["abs", "sqrt", "floor", "ceil", "nearest", "trunc"] {
            self.add_builtin_method(
                &format!("float64_{name}"),
                vec![("value", float_ty)],
                float_ty,
                builtin,
            );
        }

        self.symbol_table.add_symbol(
            builtin_sy,
            Binding::Type(Type::new(
                self.type_store.add(TypeKind::Composite(builtin)),
                SimpleSpan::dummy(self.file_id),
            )),
        );
    }

    pub fn analyze(&mut self, ast: &mut Vec<Stmt>) -> Result<(), Vec<Diagnostic>> {
        self.symbol_table.enter_scope();
        self.add_standard_library_builtins();

        let mut resolving_set = HashSet::new();
        self.do_analysis(ast, &mut resolving_set)?;

        self.symbol_table.exit_scope();

        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(self.errors.clone())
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

    fn specialized_args(&self, ty: Type, origin: Symbol) -> Option<Vec<Type>> {
        let TypeKind::Composite(cid) = *ty.get_kind(&self.type_store) else {
            return None;
        };
        let (name, args) = self
            .type_store
            .specializations
            .get(&self.type_store.composite(cid).name)?;
        (*name == origin).then(|| args.clone())
    }

    fn check_expected(&mut self, expr: &mut Expr, target: Type, resolving: &mut HashSet<Symbol>) {
        self.analyze_expected(expr, target, resolving);
        self.coerce_expr_error(expr, &target);
    }

    fn analyze_defaulted(&mut self, expr: &mut Expr, resolving: &mut HashSet<Symbol>) {
        self.analyze_expr(expr, resolving);
        self.default_unresolved_in_expr(expr);
    }

    fn fill_closure_types(
        &mut self,
        closure: &mut Function,
        params: &[TypeId],
        ret: TypeId,
        mut resolve: impl FnMut(&mut Self, TypeId) -> Option<Type>,
    ) {
        for (param, &id) in closure.prototype.params.iter_mut().zip(params) {
            if matches!(param.ty.get_kind(&self.type_store), TypeKind::Unknown)
                && let Some(ty) = resolve(self, id)
            {
                param.ty = ty;
            }
        }
        if matches!(
            closure.prototype.ty.get_kind(&self.type_store),
            TypeKind::Unknown
        ) && let Some(ty) = resolve(self, ret)
        {
            closure.prototype.ty = ty;
        }
    }

    fn default_unresolved_literals(&mut self, ast: &mut [Stmt]) {
        for stmt in ast {
            match &mut stmt.kind {
                StmtKind::Expr(expr) | StmtKind::Return(Some(expr)) => {
                    self.default_unresolved_in_expr(expr);
                }
                StmtKind::If { cond, .. } | StmtKind::While(cond, _) => {
                    self.default_unresolved_in_expr(cond);
                }
                StmtKind::For { cond, inc, .. } => {
                    self.default_unresolved_in_expr(cond);
                    self.default_unresolved_in_expr(inc);
                }
                _ => (),
            }
        }
    }

    fn default_unresolved_in_expr(&mut self, expr: &mut Expr) {
        struct LiteralDefaulter<'a>(&'a mut Analyzer);
        impl AstMut for LiteralDefaulter<'_> {
            fn visit_expr(&mut self, expr: &mut Expr) {
                match &mut expr.kind {
                    ExprKind::Closure(_) => return,
                    ExprKind::Literal(_) => {
                        let name = match expr.ty.get_kind(&self.0.type_store) {
                            TypeKind::UnresolvedLiteral(LiteralType::Int) => "Int",
                            TypeKind::UnresolvedLiteral(LiteralType::Float) => "Float",
                            TypeKind::UnresolvedLiteral(LiteralType::Bool) => "Bool",
                            _ => return,
                        };
                        if let Some(target) = self.0.lookup_type(&Symbol::intern(name)) {
                            self.0.coerce_expr_error(expr, &target);
                        } else {
                            self.0.report_error_and_set_invalid(
                                format!("Invalid type: {name}"),
                                expr,
                            );
                        }
                        return;
                    }
                    _ => walk_expr_mut(self, expr),
                }
                if let ExprKind::Tuple(tuple) = &expr.kind {
                    // Rebuild tuple type so it matches the updated children.
                    let ids = tuple.iter().map(|e| e.ty.get_id()).collect();
                    expr.ty = Type::new(self.0.type_store.add(TypeKind::Tuple(ids)), expr.ty.span);
                }
            }
        }
        LiteralDefaulter(self).visit_expr(expr);
    }

    fn analyze_block(
        &mut self,
        ast: &mut Vec<Stmt>,
        resolving: &mut HashSet<Symbol>,
        prototype: Option<&Prototype>,
    ) -> Result<Option<Type>, Vec<Diagnostic>> {
        self.symbol_table.enter_scope();
        let outer_return = prototype.map(|_| self.return_type);
        self.analysis_depth += 1;
        let result = (|| {
            let expected_ret = if let Some(proto) = prototype {
                self.resolve_signature(proto, None, resolving);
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
            self.populate_declarations(ast, resolving)?;
            for stmt in ast.iter_mut() {
                self.analyze_stmt(stmt, resolving)?;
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
                        self.analyze_stmt(&mut stmt, resolving)?;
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

    fn do_analysis(
        &mut self,
        ast: &mut Vec<Stmt>,
        resolving: &mut HashSet<Symbol>,
    ) -> Result<(), Vec<Diagnostic>> {
        self.analyze_block(ast, resolving, None).map(|_| ())
    }

    fn analyze_fn(
        &mut self,
        func: &mut Function,
        resolving: &mut HashSet<Symbol>,
    ) -> Result<(), Vec<Diagnostic>> {
        let inferred = self
            .analyze_block(&mut func.body, resolving, Some(&func.prototype))?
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

    // Resolving Self redirects a type ID. Never redirect the shared
    // protocol declaration to its first conforming type.
    fn requirement_type(
        &mut self,
        ty: Type,
        cp: CompositeId,
        resolving: &mut HashSet<Symbol>,
    ) -> Type {
        // Nested tuple and generic arguments also have mutable occurrence IDs.
        let local = self.substitute_type(&ty, &HashMap::new());
        self.resolve_type(&local, Some(cp), resolving);
        local
    }

    fn check_conformance(
        &mut self,
        cp: CompositeId,
        resolving: &mut HashSet<Symbol>,
        span: SimpleSpan,
    ) -> Result<(), Vec<Diagnostic>> {
        let cp_name = self.type_store.composite(cp).name;
        let protocols = self.type_store.composite(cp).conformances.clone();

        for pid in protocols {
            let (proto_name, associated_types, req_methods) = {
                let p = self.type_store.protocol(pid);
                (p.name, p.associated_types.clone(), p.methods.clone())
            };
            let mut missing = false;
            for name in associated_types {
                if !self.type_store.composite(cp).types.contains_key(&name) {
                    missing = true;
                    self.push_decl_err(
                        format!(
                            "{cp_name} is missing associated type {name} required by {proto_name}"
                        ),
                        span,
                    );
                }
            }
            if missing {
                continue;
            }
            for required_method in req_methods {
                let provided_method = self
                    .type_store
                    .composite(cp)
                    .methods
                    .iter()
                    .find(|(name, _)| name.as_str() == required_method.name.as_str())
                    .map(|(_, method)| method.clone());
                let Some(provided_method) = provided_method else {
                    self.errors.push(Diagnostic::error(
                        span,
                        format!(
                            "Method not found in struct {cp_name}: {}",
                            required_method.name
                        ),
                    ));
                    continue;
                };
                if required_method.params.len() == provided_method.params.len()
                    && required_method
                        .params
                        .iter()
                        .zip(&provided_method.params)
                        .any(|(a, b)| a.mode != b.mode)
                {
                    self.errors.push(Diagnostic::error(
                        span,
                        format!(
                            "Invalid prototype: Parameter ownership must match protocol method {}",
                            required_method.name
                        ),
                    ));
                }
                if required_method.params.len() != provided_method.params.len() {
                    self.errors.push(Diagnostic::error(
                        span,
                        format!(
                            "Mismatched argument count: expected {}, found {}",
                            required_method.params.len(),
                            provided_method.params.len()
                        ),
                    ));
                }
                for (required, provided) in required_method
                    .params
                    .iter()
                    .map(|p| p.ty)
                    .zip(provided_method.params.iter().map(|p| p.ty))
                    .chain([(required_method.return_type, provided_method.return_type)])
                {
                    let required = self.requirement_type(required, cp, resolving);
                    if !self.type_store.equivalent(
                        required.get_kind(&self.type_store),
                        provided.get_kind(&self.type_store),
                    ) {
                        self.errors.push(Diagnostic::error(
                            span,
                            format!(
                                "Type mismatch: expected {}, found {}",
                                self.type_store
                                    .describe(required.get_kind(&self.type_store)),
                                self.type_store
                                    .describe(provided.get_kind(&self.type_store))
                            ),
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    fn coerce_expr(&mut self, expr: &mut Expr, to_ty: &Type) -> bool {
        let target = to_ty.get_kind(&self.type_store).clone();
        let source = expr.ty.get_kind(&self.type_store);
        if self.type_store.equivalent(source, &target) {
            return true;
        }

        if let (TypeKind::Tuple(ids), ExprKind::Tuple(values)) = (&target, &mut expr.kind) {
            if ids.len() != values.len() {
                return false;
            }
            // A failed conversion must leave the original tuple intact.
            let mut converted = values.clone();
            for (id, value) in ids.iter().zip(&mut converted) {
                if !self.coerce_expr(value, &Type::new(*id, to_ty.span)) {
                    return false;
                }
            }
            *values = converted;
            expr.ty = Type::new(
                self.type_store.add(TypeKind::Tuple(
                    values.iter().map(|value| value.ty.get_id()).collect(),
                )),
                expr.span,
            );
            return true;
        }

        // Only the exact raw literal representation is valid in a builtin context.
        if matches!(
            (source, &target),
            (
                TypeKind::UnresolvedLiteral(LiteralType::Int),
                TypeKind::Builtin(BuiltinType::Int(64))
            ) | (
                TypeKind::UnresolvedLiteral(LiteralType::Bool),
                TypeKind::Builtin(BuiltinType::Bool)
            ) | (
                TypeKind::UnresolvedLiteral(LiteralType::Float),
                TypeKind::Builtin(BuiltinType::Float(64))
            )
        ) {
            expr.ty = Type::new(self.type_store.add(target), expr.span);
            return true;
        }

        let protocol = match source {
            TypeKind::UnresolvedLiteral(LiteralType::Int) => "ExpressibleByIntegerLiteral",
            TypeKind::UnresolvedLiteral(LiteralType::Float) => "ExpressibleByFloatLiteral",
            TypeKind::UnresolvedLiteral(LiteralType::Bool) => "ExpressibleByBooleanLiteral",
            _ => return false,
        };
        let TypeKind::Composite(cid) = target else {
            return false;
        };
        let def = self.type_store.composite(cid);
        if !def
            .conformances
            .iter()
            .any(|&p| self.type_store.protocol(p).name.as_str() == protocol)
        {
            return false;
        }
        let Some(inner_ty) = def
            .methods
            .iter()
            .find(|(name, f)| name.as_str() == "init" && f.params.len() == 1)
            .map(|(_, f)| f.params[0].ty)
        else {
            return false;
        };
        let mut inner = expr.clone();
        inner.ty = inner_ty;
        expr.kind = ExprKind::Coercion {
            expr: Box::new(inner),
            ty: *to_ty,
        };
        expr.ty = *to_ty;
        true
    }

    fn coerce_expr_error(&mut self, expr: &mut Expr, to_ty: &Type) {
        if !self.coerce_expr(expr, to_ty) {
            self.errors.push(Diagnostic::error(
                expr.span,
                format!(
                    "Type mismatch: expected {}, found {}",
                    self.type_store.describe(to_ty.get_kind(&self.type_store)),
                    self.type_store.describe(expr.ty.get_kind(&self.type_store)),
                ),
            ));
        }
    }

    fn convert_condition<'e>(&mut self, cond: &'e mut Expr) -> &'e mut Expr {
        let target_ty = self.lookup_type(&Symbol::intern("Bool")).unwrap();
        self.coerce_expr_error(cond, &target_ty);
        cond
    }

    fn analyze_stmt(
        &mut self,
        stmt: &mut Stmt,
        resolving: &mut HashSet<Symbol>,
    ) -> Result<(), Vec<Diagnostic>> {
        match &mut stmt.kind {
            StmtKind::Block(body) => self.do_analysis(body, resolving)?,
            StmtKind::If { cond, body, r#else } => {
                self.analyze_expr(cond, resolving);
                self.convert_condition(cond);
                self.do_analysis(body, resolving)?;
                if !r#else.is_empty() {
                    self.do_analysis(r#else, resolving)?;
                }
            }
            StmtKind::While(cond, body) => {
                self.analyze_expr(cond, resolving);
                self.convert_condition(cond);
                self.do_analysis(body, resolving)?;
            }
            StmtKind::For {
                init,
                cond,
                inc,
                body,
            } => {
                self.symbol_table.enter_scope();
                self.register_names(init);
                self.populate_members(init, resolving);
                let result: Result<(), Vec<Diagnostic>> = (|| {
                    self.analyze_stmt(init, resolving)?;
                    self.analyze_expr(cond, resolving);
                    self.analyze_expr(inc, resolving);
                    self.convert_condition(cond);
                    self.do_analysis(body, resolving)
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
                        self.analyze_defaulted(expr, resolving);
                        expr.ty
                    } else {
                        self.type_store.nil(stmt.span)
                    };
                    self.return_type = Some(inferred);
                    return Ok(());
                }
                let mismatch = if let Some(expr) = value {
                    self.analyze_expected(expr, target, resolving);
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
                    if ty.get_kind(&self.type_store) == &TypeKind::Unknown {
                        // An unannotated binding has no expected type. Resolve its
                        // literals now so later reads see a concrete value.
                        self.analyze_defaulted(expr, resolving);
                        self.type_store.set(ty.get_id(), expr.ty.get_id());
                    } else {
                        // An explicit type was provided. Check if the initializer can be coerced.
                        self.resolve_type(ty, None, resolving);
                        self.check_expected(expr, *ty, resolving);
                        self.default_unresolved_in_expr(expr);
                    }
                } else {
                    // A declaration without an initializer must have an explicit type.
                    self.resolve_type(ty, None, resolving);
                    if ty.get_kind(&self.type_store) == &TypeKind::Unknown {
                        self.errors.push(Diagnostic::error(
                            ty.span,
                            format!("Cannot infer type for {name}"),
                        ));
                    }
                }
                self.symbol_table.add_symbol(*name, Binding::Value(*ty));
            }
            StmtKind::Fn(f) => self.analyze_fn(f, resolving)?,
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
                            self.analyze_stmt(member, resolving)?;
                        }
                    }
                    Ok(())
                })();
                self.symbol_table.exit_scope();
                result?;
                self.check_conformance(cp, resolving, stmt.span)?;
            }
            StmtKind::Expr(expr) => {
                self.analyze_expr(expr, resolving);
            }
            StmtKind::Prototype(proto) => {
                self.resolve_signature(proto, None, resolving);
            }
            StmtKind::Type(_, (name, _), params) => {
                if params.is_empty()
                    && let Some(binding) = self.lookup_type(name)
                {
                    self.resolve_alias(binding, &[], stmt.span, resolving);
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

    fn report_error_and_set_invalid(&mut self, message: impl Into<String>, expr: &Expr) {
        self.errors.push(Diagnostic::error(expr.span, message));
        let invalid_id = self.type_store.add(TypeKind::Invalid);
        self.type_store.set(expr.ty.get_id(), invalid_id);
    }

    fn analyze_callee(&mut self, callee: &mut Expr, resolving: &mut HashSet<Symbol>) {
        // A direct call names a declaration; using that same name as an
        // ordinary expression materializes a checked function address.
        if let ExprKind::Variable(name) = callee.kind
            && let Some(ty) = self.lookup_value(&name)
            && matches!(ty.get_kind(&self.type_store), TypeKind::Function(_))
            && !self.function_templates.contains_key(&ty.get_id())
        {
            self.type_store.set(callee.ty.get_id(), ty.get_id());
        } else {
            self.analyze_expr(callee, resolving);
        }
    }

    fn analyze_variable(
        &mut self,
        expr: &mut Expr,
        name: Symbol,
        resolving: &mut HashSet<Symbol>,
    ) -> Result<(), String> {
        let Some(&binding) = self.symbol_table.lookup(&name) else {
            return Err(format!("Undeclared variable: {name}"));
        };
        match binding {
            Binding::Type(ty) => {
                if self.aliases.contains_key(&ty.get_id()) {
                    return Err(format!(
                        "Invalid operation: Type alias {name} is not a value"
                    ));
                }
                let ty = if matches!(ty.get_kind(&self.type_store), TypeKind::Named(_)) {
                    *self.resolve_type(&ty, None, resolving)
                } else {
                    ty
                };
                if let TypeKind::Composite(cid) = *ty.get_kind(&self.type_store) {
                    let id = self.type_store.add(TypeKind::TypeValue(cid));
                    self.type_store.set(expr.ty.get_id(), id);
                } else {
                    self.type_store.set(expr.ty.get_id(), ty.get_id());
                }
            }
            Binding::Value(ty) => {
                if self.function_templates.contains_key(&ty.get_id()) {
                    return Err(format!(
                        "Invalid operation: Generic function {name} requires a direct call"
                    ));
                }
                let ty = if matches!(ty.get_kind(&self.type_store), TypeKind::Named(_)) {
                    *self.resolve_type(&ty, None, resolving)
                } else {
                    ty
                };
                if let TypeKind::Function(decl) = ty.get_kind(&self.type_store) {
                    if decl.borrows_result
                        || decl.buffer_op.is_some()
                        || decl.params.iter().any(|p| p.mode != ParamMode::Borrow)
                    {
                        return Err("Invalid operation: Function values require borrowed parameters and an owned result".into());
                    }
                    let kind = TypeKind::Callable(
                        decl.params.iter().map(|p| p.ty.get_id()).collect(),
                        decl.return_type.get_id(),
                    );
                    let id = self.type_store.add(kind);
                    expr.kind = ExprKind::FunctionValue(name);
                    self.type_store.set(expr.ty.get_id(), id);
                    return Ok(());
                }
                self.type_store.set(expr.ty.get_id(), ty.get_id());
            }
        }
        Ok(())
    }

    fn analyze_expr<'a>(
        &mut self,
        expr: &'a mut Expr,
        resolving: &mut HashSet<Symbol>,
    ) -> &'a Type {
        if let Some((name, case)) = self.enum_call(expr) {
            if let Err(error) = self.construct_case(expr, name, case, resolving) {
                self.report_error_and_set_invalid(error.message, expr);
            }
            return &expr.ty;
        }
        match &mut expr.kind {
            ExprKind::Closure(function) => {
                if function
                    .prototype
                    .params
                    .iter()
                    .any(|p| p.ty.get_kind(&self.type_store) == &TypeKind::Unknown)
                {
                    self.report_error_and_set_invalid(
                        "Invalid operation: Cannot infer closure parameters without an expected fn type; add type annotations",
                        expr,
                    );
                    return &expr.ty;
                }
                if let Err(errors) = self.analyze_fn(function, resolving) {
                    self.errors.extend(errors);
                    let invalid = self.type_store.add(TypeKind::Invalid);
                    self.type_store.set(expr.ty.get_id(), invalid);
                    return &expr.ty;
                }
                let id = self.type_store.add(TypeKind::Callable(
                    function
                        .prototype
                        .params
                        .iter()
                        .map(|p| p.ty.get_id())
                        .collect(),
                    function.prototype.ty.get_id(),
                ));
                self.type_store.set(expr.ty.get_id(), id);
            }
            ExprKind::Match(m) => match self.check_match(m, expr.ty, expr.span, resolving) {
                Ok(ty) => expr.ty = ty,
                Err(err) => self.report_error_and_set_invalid(err.message, expr),
            },
            ExprKind::Literal(syntax::ast::Literal::Str(text)) => {
                if let Some(ty) = self.lookup_type(&Symbol::intern("String"))
                    && let TypeKind::Composite(cid) = *ty.get_kind(&self.type_store)
                    && let Some(storage) =
                        self.resolve_member_type(cid, Symbol::intern("Storage"), resolving)
                {
                    let bytes = Expr {
                        kind: ExprKind::Literal(syntax::ast::Literal::Str(std::mem::take(text))),
                        ty: storage,
                        span: expr.span,
                    };
                    expr.kind = ExprKind::Record(vec![(Symbol::intern("bytes"), bytes)]);
                    expr.ty = ty;
                } else {
                    self.report_error_and_set_invalid("Invalid type: String.Storage", expr);
                }
            }
            ExprKind::Literal(lit) => {
                let literal_type = lit.literal_type(expr.span, &mut self.type_store);
                self.resolve_type(&literal_type, None, resolving);
                self.type_store.set(expr.ty.get_id(), literal_type.get_id());
            }
            ExprKind::Variable(name) => {
                let name = *name;
                if let Err(msg) = self.analyze_variable(expr, name, resolving) {
                    self.report_error_and_set_invalid(msg, expr);
                }
            }
            ExprKind::BinOp(op)
                if matches!(op.op, BinOp::Assign) && matches!(op.lhs.kind, ExprKind::Index(..)) =>
            {
                let ExprKind::BinOp(op) =
                    std::mem::replace(&mut expr.kind, ExprKind::Literal(syntax::ast::Literal::Nil))
                else {
                    unreachable!()
                };
                let ExprKind::Index(receiver, index) = op.lhs.kind else {
                    unreachable!()
                };
                expr.kind = self.subscript(receiver, *index, Some(*op.rhs));
                return self.analyze_expr(expr, resolving);
            }
            ExprKind::BinOp(op) => {
                self.analyze_expr(&mut op.lhs, resolving);
                if matches!(op.op, BinOp::Assign) {
                    self.check_expected(&mut op.rhs, op.lhs.ty, resolving);
                    self.type_store.set(expr.ty.get_id(), op.lhs.ty.get_id());
                } else if matches!(op.op, BinOp::And | BinOp::Or) {
                    self.convert_condition(&mut op.lhs);
                    self.analyze_expr(&mut op.rhs, resolving);
                    self.convert_condition(&mut op.rhs);
                    self.type_store.set(expr.ty.get_id(), op.lhs.ty.get_id());
                } else {
                    self.analyze_expr(&mut op.rhs, resolving);
                    let method = match self.operator(op, expr.span) {
                        Ok(method) => method,
                        Err(err) => {
                            self.report_error_and_set_invalid(err.message, expr);
                            return &expr.ty;
                        }
                    };
                    let result = method.return_type;
                    let name = method.name;
                    let callee_ty =
                        Type::new(self.type_store.add(TypeKind::Function(method)), expr.span);
                    let ExprKind::BinOp(op) = std::mem::replace(
                        &mut expr.kind,
                        ExprKind::Literal(syntax::ast::Literal::Nil),
                    ) else {
                        unreachable!()
                    };
                    expr.kind = ExprKind::Call(CallExpr {
                        callee: Box::new(Expr {
                            kind: ExprKind::Access(op.lhs, name),
                            ty: callee_ty,
                            span: expr.span,
                        }),
                        args: vec![*op.rhs],
                        generic_args: None,
                    });
                    self.type_store.set(expr.ty.get_id(), result.get_id());
                }
            }
            ExprKind::UnaryOp(op) => {
                self.analyze_expr(&mut op.rhs, resolving);
                let name = match op.op {
                    syntax::ast::UnaryOp::Not => "Bool",
                    syntax::ast::UnaryOp::Neg | syntax::ast::UnaryOp::Pos => {
                        let operand = op.rhs.ty.get_kind(&self.type_store);
                        if matches!(operand, TypeKind::UnresolvedLiteral(LiteralType::Float))
                            || matches!(operand, TypeKind::Composite(cid) if self.type_store.composite(*cid).name.as_str() == "Float")
                        {
                            "Float"
                        } else {
                            "Int"
                        }
                    }
                };
                if let Some(target) = self.lookup_type(&Symbol::intern(name)) {
                    self.coerce_expr_error(&mut op.rhs, &target);
                    self.type_store.set(expr.ty.get_id(), target.get_id());
                } else {
                    self.report_error_and_set_invalid(format!("Invalid type: {name}"), expr);
                }
            }
            ExprKind::Call(call_expr) => {
                if let Some(result) = self.buffer_call(call_expr, expr.span, resolving) {
                    match result {
                        Ok(ty) => expr.ty = ty,
                        Err(error) => self.report_error_and_set_invalid(error.message, expr),
                    }
                    return &expr.ty;
                }
                let analyzed = match self.specialize_call(call_expr, expr.ty, expr.span, resolving)
                {
                    Ok(analyzed) => analyzed,
                    Err(error) => {
                        self.errors.push(error);
                        let invalid = self.type_store.add(TypeKind::Invalid);
                        self.type_store.set(expr.ty.get_id(), invalid);
                        return &expr.ty;
                    }
                };

                if matches!(
                    call_expr.callee.ty.get_kind(&self.type_store),
                    TypeKind::Invalid
                ) {
                    self.type_store
                        .set(expr.ty.get_id(), call_expr.callee.ty.get_id());
                    return &expr.ty;
                }
                let Some(function) = call_expr
                    .callee
                    .ty
                    .get_kind(&self.type_store)
                    .signature(call_expr.callee.span)
                else {
                    self.report_error_and_set_invalid(
                        "Invalid call expression: Expected a callable value",
                        expr,
                    );
                    return &expr.ty;
                };
                if call_expr.generic_args.is_some() {
                    self.report_error_and_set_invalid(
                        format!("Type is not generic: {}", function.name),
                        expr,
                    );
                    return &expr.ty;
                }
                let mut params = function.params.as_slice();
                if function.parent.is_some() && !function.is_static {
                    let (Some((receiver_param, rest)), ExprKind::Access(receiver, _)) =
                        (params.split_first(), &mut call_expr.callee.kind)
                    else {
                        self.report_error_and_set_invalid(
                            "Invalid call expression: Missing method receiver",
                            expr,
                        );
                        return &expr.ty;
                    };
                    self.coerce_expr_error(receiver, &receiver_param.ty);
                    params = rest;
                }
                if params.len() != call_expr.args.len() {
                    self.report_error_and_set_invalid(
                        format!(
                            "Mismatched argument count: expected {}, found {}",
                            params.len(),
                            call_expr.args.len()
                        ),
                        expr,
                    );
                    return &expr.ty;
                }
                for (index, (arg, param)) in call_expr.args.iter_mut().zip(params).enumerate() {
                    if !analyzed.contains(&index) {
                        self.check_expected(arg, param.ty, resolving);
                    } else {
                        self.coerce_expr_error(arg, &param.ty);
                    }
                }
                self.type_store
                    .set(expr.ty.get_id(), function.return_type.get_id());
            }
            ExprKind::Index(..) => {
                // Subscripts use the same receiver, visibility and argument checks as methods.
                let ExprKind::Index(receiver, index) =
                    std::mem::replace(&mut expr.kind, ExprKind::Literal(syntax::ast::Literal::Nil))
                else {
                    unreachable!()
                };
                expr.kind = self.subscript(receiver, *index, None);
                return self.analyze_expr(expr, resolving);
            }
            ExprKind::Ternary { cond, then, r#else } => {
                self.analyze_expr(cond, resolving);
                self.convert_condition(cond);
                let expected = expr.ty;
                if matches!(expected.get_kind(&self.type_store), TypeKind::Unknown) {
                    self.analyze_defaulted(then, resolving);
                    self.check_expected(r#else, then.ty, resolving);
                    self.type_store.set(expr.ty.get_id(), then.ty.get_id());
                } else {
                    self.check_expected(then, expected, resolving);
                    self.check_expected(r#else, expected, resolving);
                }
            }
            ExprKind::Array(items) => {
                match self.array_literal(items, expr.ty, expr.span, resolving) {
                    Ok(ty) => expr.ty = ty,
                    Err(error) => self.report_error_and_set_invalid(error.message, expr),
                }
            }
            ExprKind::Tuple(exprs) => {
                let mut types = Vec::new();
                for expr in exprs {
                    types.push(*self.analyze_expr(expr, resolving));
                }
                let tuple_type = self.type_store.add(TypeKind::Tuple(
                    types.into_iter().map(|t| t.get_id()).collect(),
                ));
                self.type_store.set(expr.ty.get_id(), tuple_type);
            }
            ExprKind::StructInstantiation(inst) => {
                match self.constructor(inst, expr.span, resolving, None) {
                    Ok(ty) => expr.ty = ty,
                    Err(err) => self.report_error_and_set_invalid(err.message, expr),
                }
            }
            ExprKind::Access(lhs, _) => {
                self.analyze_expr(lhs, resolving);
                self.resolve_access(expr, resolving);
            }
            _ => {
                let nil = self.type_store.add(TypeKind::Nil);
                self.type_store.set(expr.ty.get_id(), nil);
            }
        }

        if let TypeKind::Unknown = expr.ty.get_kind(&self.type_store) {
            self.report_error_and_set_invalid(format!("Cannot infer type for {expr}"), expr);
        }

        &expr.ty
    }

    fn subscript(&mut self, receiver: Box<Expr>, index: Expr, value: Option<Expr>) -> ExprKind {
        let name = if value.is_some() { "[]=" } else { "[]" };
        let mut args = vec![index];
        args.extend(value);
        ExprKind::Call(CallExpr {
            callee: Box::new(Expr {
                span: receiver.span,
                ty: Type::new(self.type_store.add(TypeKind::Unknown), receiver.span),
                kind: ExprKind::Access(receiver, Symbol::intern(name)),
            }),
            args,
            generic_args: None,
        })
    }

    fn private_member_error(
        &self,
        name: Symbol,
        member: &str,
        array_element: Option<Type>,
        span: SimpleSpan,
    ) -> Option<&'static str> {
        let is_stdlib = self.type_store.is_stdlib_file(span.file_id);
        if !self.can_access_file_storage(span)
            && name.as_str() == "File"
            && matches!(member, "handle" | "writable")
        {
            Some("Invalid access expression: File storage is private")
        } else if !is_stdlib
            && matches!(
                (name.as_str(), member),
                ("Int" | "Float" | "Bool", "value") | ("String", "bytes")
            )
        {
            Some("Invalid access expression: Primitive storage is private to the standard library")
        } else if array_element.is_some()
            && !is_stdlib
            && matches!(member, "storage" | "count" | "reserved")
        {
            Some("Invalid access expression: Array storage is private")
        } else if let Some(element) = array_element
            && !is_stdlib
            && matches!(member, "clone" | "push")
            && !self.type_store.is_copyable(element)
        {
            Some("Invalid operation: This array operation requires copyable elements")
        } else {
            None
        }
    }

    fn resolve_access(&mut self, expr: &mut Expr, resolving: &mut HashSet<Symbol>) {
        let ExprKind::Access(lhs, field_name) = &mut expr.kind else {
            unreachable!()
        };
        if matches!(
            lhs.ty.get_kind(&self.type_store),
            TypeKind::UnresolvedLiteral(_)
        ) {
            self.default_unresolved_in_expr(lhs);
        }
        let lhs_ty = lhs.ty;
        match self.type_store.get(lhs_ty.get_id()).clone() {
            TypeKind::Composite(cid) => {
                let def = self.type_store.composite(cid);
                let name = def.name;
                let member = field_name.as_str();
                if !def.cases.is_empty() {
                    self.report_error_and_set_invalid(
                        "Invalid access expression: Use match to access an enum payload",
                        expr,
                    );
                    return;
                }
                let array_element = self.type_store.array_element(name);
                if let Some(msg) = self.private_member_error(name, member, array_element, expr.span)
                {
                    self.report_error_and_set_invalid(msg, expr);
                    return;
                }
                if let Some(element) = array_element
                    && member == "[]"
                    && self.type_store.requires_drop(element)
                    && let Some((_, method)) = self
                        .type_store
                        .composite(cid)
                        .methods
                        .iter()
                        .find(|(n, _)| n == field_name)
                {
                    let mut getter = (**method).clone();
                    getter.borrows_result = true;
                    expr.ty = Type::new(
                        self.type_store.add(TypeKind::Function(Rc::new(getter))),
                        expr.span,
                    );
                    return;
                }
                if let Some(field_ty) = self
                    .type_store
                    .composite(cid)
                    .fields
                    .iter()
                    .find(|(n, _, _)| n == field_name)
                    .map(|(_, ty, _)| *ty)
                {
                    self.resolve_type(&field_ty, None, resolving);
                    self.type_store.set(expr.ty.get_id(), field_ty.get_id());
                } else if let Some(method_ty) = self
                    .type_store
                    .composite(cid)
                    .methods
                    .iter()
                    .find(|f| f.0 == *field_name)
                    .map(|(_, m)| m.clone())
                {
                    if !method_ty.is_pub {
                        self.report_error_and_set_invalid(
                            "Invalid access expression: Cannot access a non public field",
                            expr,
                        );
                    } else {
                        let fn_ty = self.type_store.add(TypeKind::Function(method_ty));
                        self.type_store.set(expr.ty.get_id(), fn_ty);
                    }
                } else {
                    let msg = if self.type_store.abstract_parameters.contains_key(&name) {
                        format!("Type parameter {name} has no declared requirement for `{member}`")
                    } else {
                        format!("Field not found in struct {name}: {member}")
                    };
                    self.report_error_and_set_invalid(msg, expr);
                }
            }
            TypeKind::TypeValue(cid) => {
                let def = self.type_store.composite(cid);
                let name = def.name;
                if !def.cases.is_empty() {
                    self.report_error_and_set_invalid(
                        "Invalid access expression: Use match to access an enum payload",
                        expr,
                    );
                } else if def.fields.iter().any(|f| f.0 == *field_name) {
                    self.report_error_and_set_invalid(
                        "Invalid access expression: Cannot access a non static field",
                        expr,
                    );
                } else if let Some(method_ty) = def
                    .methods
                    .iter()
                    .find(|f| f.0 == *field_name)
                    .map(|(_, m)| m.clone())
                {
                    if !method_ty.is_static {
                        self.report_error_and_set_invalid(
                            "Invalid access expression: Cannot access a non static field",
                            expr,
                        );
                    } else {
                        let fn_ty = self.type_store.add(TypeKind::Function(method_ty));
                        self.type_store.set(expr.ty.get_id(), fn_ty);
                    }
                } else if let Some(ty) = self.resolve_member_type(cid, *field_name, resolving) {
                    self.type_store.set(expr.ty.get_id(), ty.get_id());
                } else {
                    self.report_error_and_set_invalid(
                        format!("Field not found in struct {name}: {field_name}"),
                        expr,
                    );
                }
            }
            TypeKind::Tuple(values) => {
                match field_name
                    .as_str()
                    .parse::<usize>()
                    .map(|idx| values.get(idx))
                {
                    Ok(Some(&ret_ty)) => self.type_store.set(expr.ty.get_id(), ret_ty),
                    Ok(None) => self.report_error_and_set_invalid(
                        "Invalid access expression: Index does not exist on tuple",
                        expr,
                    ),
                    Err(_) => self.report_error_and_set_invalid(
                        "Invalid access expression: Cannot index a tuple type with a non-integer",
                        expr,
                    ),
                }
            }
            i => {
                self.report_error_and_set_invalid(
                    format!(
                        "Invalid access expression: cannot access type member on `{}` saw LHS `{i}`",
                        lhs_ty.get_kind(&self.type_store),
                    ),
                    expr,
                );
            }
        }
    }

    fn analyze_expected(&mut self, expr: &mut Expr, target: Type, resolving: &mut HashSet<Symbol>) {
        if let ExprKind::Closure(f) = &mut expr.kind
            && let TypeKind::Callable(params, ret) = target.get_kind(&self.type_store).clone()
        {
            self.fill_closure_types(f, &params, ret, |_, id| Some(Type::new(id, target.span)));
        }

        self.provide_context(expr, target);
        self.analyze_expr(expr, resolving);
    }

    // Supply generic arguments before the initializer's literals default.
    fn provide_context(&mut self, expr: &mut Expr, target: Type) {
        if matches!(
            expr.kind,
            ExprKind::Call(_) | ExprKind::Match(_) | ExprKind::Array(_) | ExprKind::Ternary { .. }
        ) || self.enum_call(expr).is_some()
        {
            expr.ty = Type::new(
                self.type_store
                    .add(target.get_kind(&self.type_store).clone()),
                expr.span,
            );
            return;
        }
        if let (ExprKind::Tuple(values), TypeKind::Tuple(types)) =
            (&mut expr.kind, target.get_kind(&self.type_store).clone())
        {
            for (value, id) in values.iter_mut().zip(types) {
                self.provide_context(value, Type::new(id, value.span));
            }
        }
        if let ExprKind::StructInstantiation(inst) = &mut expr.kind
            && inst.generic_args.is_none()
        {
            inst.generic_args = self.specialized_args(target, inst.name);
        }
    }

    fn constructor(
        &mut self,
        inst: &mut StructInstantiationExpr,
        span: SimpleSpan,
        resolving: &mut HashSet<Symbol>,
        case: Option<Symbol>,
    ) -> Result<Type, Diagnostic> {
        let missing = || Diagnostic::error(span, format!("Struct not found: {}", inst.name));
        if !self.type_store.is_stdlib_file(span.file_id) {
            let message = match inst.name.as_str() {
                "Int" | "Float" | "Bool" => {
                    Some(format!("Use a literal to initialize {}", inst.name))
                }
                "String" => Some("Use a string literal to initialize String".into()),
                "Array" => Some("Use an array literal to initialize Array".into()),
                _ => None,
            };
            if let Some(message) = message {
                return Err(crate::invalid(span, message));
            }
        }
        let mut concrete = self.lookup_type(&inst.name).ok_or_else(missing)?;
        let base_id = concrete
            .get_kind(&self.type_store)
            .composite()
            .ok_or_else(missing)?;
        if self.type_store.composite(base_id).name.as_str() == "File"
            && !self.can_access_file_storage(span)
        {
            return Err(crate::invalid(
                span,
                "Use File.openRead or File.openWrite to open a file",
            ));
        }
        enums::check_constructor(
            self.type_store.composite(base_id),
            case,
            inst.fields.len(),
            span,
        )?;
        let mut analyzed = HashSet::new();
        let mut seen = HashSet::new();
        for (name, field) in &inst.fields {
            if !seen.insert(*name) {
                return Err(Diagnostic::error(
                    field.span,
                    format!("Duplicate struct field: {name}"),
                ));
            }
        }
        if inst.generic_args.is_none()
            && let Some(template) = self.type_store.composite(base_id).template.clone()
        {
            let params = template.generic_params.as_deref().unwrap_or_default();
            let field_types: HashMap<Symbol, Type> = template
                .body
                .iter()
                .filter_map(|s| match &s.kind {
                    StmtKind::VarDecl(key, _, ty, _) => Some((*key, *ty)),
                    _ => None,
                })
                .collect();
            let mut items = Vec::new();
            let mut item_names = Vec::new();
            for (name, field) in &mut inst.fields {
                if let Some(&pattern) = field_types.get(name) {
                    items.push((pattern, field));
                    item_names.push(*name);
                }
            }
            let mut analyzed_indices = HashSet::new();
            let args = self.infer_generic_args(
                params,
                items,
                None,
                &mut analyzed_indices,
                span,
                resolving,
            )?;
            for idx in analyzed_indices {
                analyzed.insert(item_names[idx]);
            }
            inst.generic_args = Some(args);
        }
        if let Some(args) = inst.generic_args.take() {
            concrete = self.instantiate_struct(inst.name, &args, span)?;
        }
        let cid = concrete
            .get_kind(&self.type_store)
            .composite()
            .ok_or_else(missing)?;
        inst.name = self.type_store.composite(cid).name;
        let fields = self.type_store.composite(cid).fields.clone();
        for (name, field) in &mut inst.fields {
            let Some((_, ty, _)) = fields.iter().find(|(key, _, _)| key == name) else {
                return Err(Diagnostic::error(
                    field.span,
                    format!("Field not found in struct {}: {name}", inst.name),
                ));
            };
            if !analyzed.contains(name) {
                self.check_expected(field, *ty, resolving);
            } else {
                self.coerce_expr_error(field, ty);
            }
        }
        Ok(concrete)
    }

    fn instantiate_struct(
        &mut self,
        name: Symbol,
        generic_args: &[Type],
        span: SimpleSpan,
    ) -> Result<Type, Diagnostic> {
        let generic_struct_type = self
            .lookup_type(&name)
            .ok_or_else(|| Diagnostic::error(span, format!("Struct not found: {name}")))?;
        let cid = generic_struct_type
            .get_kind(&self.type_store)
            .composite()
            .ok_or_else(|| Diagnostic::error(span, format!("Type is not generic: {name}")))?;

        let template = self
            .type_store
            .composite(cid)
            .template
            .clone()
            .ok_or_else(|| Diagnostic::error(span, format!("Type is not generic: {name}")))?;
        let generic_params = template.generic_params.as_ref().unwrap();
        let args = self.resolve_arguments(generic_params, generic_args, span)?;
        let cache_key = (name, args);
        if let Some(id) = self.instantiation_cache.get(&cache_key) {
            return Ok(Type::new(*id, span));
        }

        let (concrete, stmt) = self.build_struct(&template, generic_args, cache_key.1, span);
        self.pending_stmts.push((stmt, Some(concrete)));
        Ok(concrete)
    }

    fn build_struct(
        &mut self,
        template: &UncompiledCompositeType,
        generic_args: &[Type],
        keys: Vec<ResolvedType>,
        span: SimpleSpan,
    ) -> (Type, Stmt) {
        let name = template.name;
        let generic_params = template.generic_params.as_ref().unwrap();
        let substitution_map: HashMap<Symbol, &Type> = generic_params
            .iter()
            .map(|(name, _)| *name)
            .zip(generic_args.iter())
            .collect();

        let mut substituted_body = self.substitute_stmts(&template.body, &substitution_map);
        let mut conformances = template.conformances.clone();
        for implementation in &template.conditional {
            let Some(&&argument) = substitution_map.get(&implementation.parameter) else {
                continue;
            };
            if implementation
                .bounds
                .protocols
                .iter()
                .all(|bound| self.satisfies(argument, *bound))
            {
                conformances.push(implementation.protocol);
                substituted_body
                    .extend(self.substitute_stmts(&implementation.methods, &substitution_map));
            }
        }

        let new_name = self.specialized_name(name, generic_args);
        let new_struct_stmt = Stmt {
            kind: StmtKind::Struct(UncompiledCompositeType {
                is_pub: template.is_pub,
                cases: template.cases.clone(),
                name: new_name,
                generic_params: None,
                body: substituted_body,
                conformances,
                conditional: vec![],
            }),
            span,
        };

        self.register_names(&new_struct_stmt);
        let concrete = self.lookup_type(&new_name).unwrap();
        self.type_store
            .specializations
            .insert(new_name, (name, generic_args.to_vec()));
        self.instantiation_cache
            .insert((name, keys), concrete.get_id());
        self.register_struct_types(&new_struct_stmt);
        self.populate_members(&new_struct_stmt, &mut HashSet::new());
        (concrete, new_struct_stmt)
    }

    fn substitute_type(&mut self, ty: &Type, substitution_map: &HashMap<Symbol, &Type>) -> Type {
        let kind = ty.get_kind(&self.type_store).clone();
        let next = match kind {
            TypeKind::Named(name) if substitution_map.contains_key(&name) => {
                substitution_map[&name].get_kind(&self.type_store).clone()
            }
            other => match other
                .try_map_children(|id| {
                    Ok::<_, std::convert::Infallible>(
                        self.substitute_type(&Type::new(id, ty.span), substitution_map)
                            .get_id(),
                    )
                })
                .unwrap()
            {
                Some(mapped) => mapped,
                None => other,
            },
        };
        // Resolution mutates the external ID. Each specialization needs its own.
        Type::new(self.type_store.add(next), ty.span)
    }

    fn substitute_stmts(
        &mut self,
        stmts: &[Stmt],
        substitution_map: &HashMap<Symbol, &Type>,
    ) -> Vec<Stmt> {
        stmts
            .iter()
            .map(|stmt| self.substitute_stmt(stmt, substitution_map))
            .collect()
    }

    fn substitute_stmt(&mut self, stmt: &Stmt, substitution_map: &HashMap<Symbol, &Type>) -> Stmt {
        struct Substituter<'a, 'b> {
            analyzer: &'a mut Analyzer,
            map: &'b HashMap<Symbol, &'b Type>,
        }
        impl Substituter<'_, '_> {
            fn visit_fn(&mut self, func: &mut Function) {
                func.prototype.ty = self.analyzer.substitute_type(&func.prototype.ty, self.map);
                for param in &mut func.prototype.params {
                    param.ty = self.analyzer.substitute_type(&param.ty, self.map);
                }
                for s in &mut func.body {
                    self.visit_stmt(s);
                }
            }
        }
        impl AstMut for Substituter<'_, '_> {
            fn visit_stmt(&mut self, stmt: &mut Stmt) {
                match &mut stmt.kind {
                    StmtKind::VarDecl(_, _, ty, _) => {
                        *ty = self.analyzer.substitute_type(ty, self.map);
                    }
                    StmtKind::Type(_, (_, ty), params) => {
                        let map: HashMap<_, _> = self
                            .map
                            .iter()
                            .filter(|(name, _)| !params.contains(name))
                            .map(|(&name, &ty)| (name, ty))
                            .collect();
                        *ty = self.analyzer.substitute_type(ty, &map);
                        return;
                    }
                    StmtKind::Fn(func) => {
                        self.visit_fn(func);
                        return;
                    }
                    _ => {}
                }
                walk_stmt_mut(self, stmt);
            }

            fn visit_expr(&mut self, expr: &mut Expr) {
                expr.ty = self.analyzer.substitute_type(&expr.ty, self.map);
                match &mut expr.kind {
                    ExprKind::Closure(func) => {
                        self.visit_fn(func);
                        return;
                    }
                    ExprKind::Call(call) => {
                        for ty in call.generic_args.iter_mut().flatten() {
                            *ty = self.analyzer.substitute_type(ty, self.map);
                        }
                    }
                    ExprKind::StructInstantiation(inst) => {
                        for ty in inst.generic_args.iter_mut().flatten() {
                            *ty = self.analyzer.substitute_type(ty, self.map);
                        }
                    }
                    ExprKind::Coercion { ty, .. } => {
                        *ty = self.analyzer.substitute_type(ty, self.map);
                    }
                    _ => {}
                }
                walk_expr_mut(self, expr);
            }
        }
        let mut cloned = stmt.clone();
        Substituter {
            analyzer: self,
            map: substitution_map,
        }
        .visit_stmt(&mut cloned);
        cloned
    }

    fn resolve_member_type(
        &mut self,
        owner: CompositeId,
        name: Symbol,
        resolving: &mut HashSet<Symbol>,
    ) -> Option<Type> {
        let ty = self.type_store.composite(owner).types.get(&name).copied()?;
        if self.aliases.contains_key(&ty.get_id()) {
            return Some(self.resolve_alias(ty, &[], ty.span, resolving));
        }
        self.resolve_type(&ty, Some(owner), resolving);
        Some(ty)
    }

    fn resolve_type<'a>(
        &mut self,
        ty: &'a Type,
        self_struct_def: Option<CompositeId>,
        resolving: &mut HashSet<Symbol>,
    ) -> &'a Type {
        let current_type_kind = self.type_store.get(ty.get_id()).clone();
        match current_type_kind {
            TypeKind::Named(name) => {
                let resolved_id = if name.as_str() == "Self" {
                    if let Some(ct) = self_struct_def {
                        self.type_store.add(TypeKind::Composite(ct))
                    } else if let Some(owner) = self.lookup_type(&name) {
                        owner.get_id()
                    } else {
                        self.fail_type(
                            "Invalid type declaration: Cannot use \"Self\" outside a Struct",
                            ty.span,
                        )
                        .get_id()
                    }
                } else if let Some(owner) = self_struct_def
                    && let Some(member) = self.type_store.composite(owner).types.get(&name).copied()
                {
                    self.resolve_alias(member, &[], ty.span, resolving).get_id()
                } else if resolving.contains(&name) {
                    self.fail_type(format!("Cyclic type definition: {name}"), ty.span)
                        .get_id()
                } else if let Some(resolved_ty) = self.lookup_type(&name) {
                    if self.aliases.contains_key(&resolved_ty.get_id()) {
                        self.resolve_alias(resolved_ty, &[], ty.span, resolving)
                            .get_id()
                    } else {
                        resolving.insert(name);
                        let id = self
                            .resolve_type(&resolved_ty, self_struct_def, resolving)
                            .get_id();
                        resolving.remove(&name);
                        id
                    }
                } else {
                    self.fail_type(format!("Invalid type: {name}"), ty.span)
                        .get_id()
                };
                self.type_store.set(ty.get_id(), resolved_id);
            }
            TypeKind::GenericInstance(base_type_id, arg_type_ids) => {
                let base_type = Type::new(base_type_id, ty.span);
                let arg_types: Vec<Type> = arg_type_ids
                    .iter()
                    .map(|id| Type::new(*id, ty.span))
                    .collect();
                for arg in &arg_types {
                    self.resolve_type(arg, self_struct_def, resolving);
                }
                let applied =
                    self.apply_type(base_type, &arg_types, ty.span, self_struct_def, resolving);
                self.type_store.set(ty.get_id(), applied.get_id());
            }
            TypeKind::Callable(..) | TypeKind::Tuple(..) => {
                current_type_kind.for_each_child(|id| {
                    self.resolve_type(&Type::new(id, ty.span), self_struct_def, resolving);
                });
            }
            TypeKind::Access(obj_id, field) => {
                let result =
                    match self.member_binding(obj_id, field, ty.span, self_struct_def, resolving) {
                        Some(binding) => self.resolve_alias(binding, &[], ty.span, resolving),
                        None => self.invalid_type(ty.span),
                    };
                self.type_store.set(ty.get_id(), result.get_id());
            }
            _ => (),
        };

        ty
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
