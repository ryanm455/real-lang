mod aliases;
mod arrays;
mod enums;
mod generics;
use errors::{FileId, Located, SemanticError, SimpleSpan};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use symbols::interner::Symbol;
use symbols::table::SymbolTable;
use syntax::ast::{
    BinOp, BinOpExpr, CallExpr, Expr, ExprKind, Function, GenericBounds, GenericParameter,
    Prototype, Stmt, StmtKind, StructInstantiationExpr, UnaryOpExpr, UncompiledCompositeType,
};
use syntax::ty::{
    BuiltinType, CompositeType as SyntaxCompositeType, ConvertFunctionType, FunctionType,
    LiteralType, ProtocolType, Type, TypeId, TypeKind,
};
use syntax::type_provider::{ResolvedType, TypeStorage};

/// Resolve declarations and specialize templates against a shared type store.
pub struct Analyzer {
    symbol_table: SymbolTable<Type>,
    errors: Vec<Located<SemanticError>>,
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
    // Resolve an operator once, using the receiver's declaration. The result
    // need not be the same type as either operand.
    fn operator(
        &mut self,
        op: &mut BinOpExpr,
        span: SimpleSpan,
    ) -> Result<Rc<FunctionType>, Located<SemanticError>> {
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
            TypeKind::CompositeInstance(def) => def
                .borrow()
                .methods
                .iter()
                .find(|(name, f)| *name == symbol && !f.is_static && f.params.len() == 2)
                .map(|(_, f)| f.clone()),
            _ => None,
        }
        .ok_or_else(|| {
            let error = match kind {
                TypeKind::CompositeInstance(def)
                    if self
                        .type_store
                        .abstract_parameters
                        .contains_key(&def.borrow().name) =>
                {
                    SemanticError::MissingRequirement {
                        parameter: def.borrow().name.to_string(),
                        member: symbol.to_string(),
                    }
                }
                _ => SemanticError::MethodNotFound {
                    struct_name: self.type_store.describe(kind),
                    method_name: symbol.to_string(),
                },
            };
            Located::new(error, span)
        })?;
        for (operand, (_, param)) in [&mut op.lhs, &mut op.rhs].into_iter().zip(&method.params) {
            let target = self.convert_definition_to_instance(param);
            self.coerce_expr_error(operand, &target);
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

    fn add_builtin_type(
        &mut self,
        name: &str,
        ty: BuiltinType,
        builtin_ty_rc: &Rc<RefCell<SyntaxCompositeType>>,
    ) -> Type {
        let ty_id = self.type_store.add(TypeKind::Builtin(ty));
        let new_ty = Type::new(ty_id, SimpleSpan::dummy(self.file_id));
        builtin_ty_rc
            .borrow_mut()
            .types
            .insert(Symbol::intern(name), new_ty);
        new_ty
    }

    fn add_builtin_method(
        &mut self,
        name: &str,
        params: Vec<(&str, Type)>,
        return_type: Type,
        builtin_ty_rc: &Rc<RefCell<SyntaxCompositeType>>,
    ) {
        let fn_ty = Rc::new(FunctionType {
            modes: vec![syntax::ast::ParamMode::Borrow; params.len()],
            borrows_result: false,
            buffer_op: None,
            params: params
                .into_iter()
                .map(|(name, ty)| (Symbol::intern(name), ty))
                .collect(),
            return_type,
            is_static: true,
            is_pub: true,
            parent: Some(builtin_ty_rc.clone()),
            name: Symbol::intern(name),
        });
        builtin_ty_rc
            .borrow_mut()
            .methods
            .push((Symbol::intern(name), fn_ty));
    }

    fn add_standard_library_builtins(&mut self) {
        let builtin_sy = Symbol::intern("Builtin");

        let builtin_ty_rc = Rc::new(RefCell::new(SyntaxCompositeType {
            cases: vec![],
            name: builtin_sy,
            fields: vec![],
            methods: vec![],
            types: HashMap::new(),
            parent: None,
            conformances: vec![],
            template: None,
        }));

        let int64_ty = self.add_builtin_type("Int64", BuiltinType::Int(64), &builtin_ty_rc);
        let byte = self.add_builtin_type("UInt8", BuiltinType::Int(8), &builtin_ty_rc);
        self.add_builtin_method(
            "byte_to_int",
            vec![("byte", byte)],
            int64_ty,
            &builtin_ty_rc,
        );
        self.add_builtin_method(
            "int_to_byte",
            vec![("value", int64_ty)],
            byte,
            &builtin_ty_rc,
        );
        let float_ty = self.add_builtin_type("Float64", BuiltinType::Float(64), &builtin_ty_rc);
        let bool_ty = self.add_builtin_type("Bool", BuiltinType::Bool, &builtin_ty_rc);
        self.add_builtin_type("RawPointer", BuiltinType::RawPointer, &builtin_ty_rc);
        let void = self.add_builtin_type("Void", BuiltinType::Void, &builtin_ty_rc);
        self.add_builtin_method("write_byte", vec![("byte", byte)], void, &builtin_ty_rc);

        for (names, result) in [
            (
                &[
                    "add", "sub", "mul", "div", "rem", "and", "or", "xor", "shl", "shr",
                ][..],
                int64_ty,
            ),
            (&["eq", "ne", "lt", "le", "gt", "ge"][..], bool_ty),
        ] {
            for name in names {
                self.add_builtin_method(
                    &format!("int64_{name}"),
                    vec![("a", int64_ty), ("b", int64_ty)],
                    result,
                    &builtin_ty_rc,
                );
            }
        }

        for (names, result) in [
            (&["add", "sub", "mul", "div"][..], float_ty),
            (&["eq", "ne", "lt", "le", "gt", "ge"][..], bool_ty),
        ] {
            for name in names {
                self.add_builtin_method(
                    &format!("float64_{name}"),
                    vec![("a", float_ty), ("b", float_ty)],
                    result,
                    &builtin_ty_rc,
                );
            }
        }
        for name in ["abs", "sqrt", "floor", "ceil", "nearest", "trunc"] {
            self.add_builtin_method(
                &format!("float64_{name}"),
                vec![("value", float_ty)],
                float_ty,
                &builtin_ty_rc,
            );
        }
        for (name, input, output) in [
            ("int64_not", int64_ty, int64_ty),
            ("int64_to_float64", int64_ty, float_ty),
            ("float64_to_int64", float_ty, int64_ty),
        ] {
            self.add_builtin_method(name, vec![("value", input)], output, &builtin_ty_rc);
        }

        self.add_builtin_method(
            "bool_eq",
            vec![("arg1", bool_ty), ("arg2", bool_ty)],
            bool_ty,
            &builtin_ty_rc,
        );

        self.add_builtin_method(
            "bool_neq",
            vec![("arg1", bool_ty), ("arg2", bool_ty)],
            bool_ty,
            &builtin_ty_rc,
        );

        self.symbol_table.add_symbol(
            builtin_sy,
            Type::new(
                self.type_store
                    .add(TypeKind::CompositeInstance(builtin_ty_rc)),
                SimpleSpan::dummy(self.file_id),
            ),
        );
    }

    pub fn analyze(&mut self, ast: &mut Vec<Stmt>) -> Result<(), Vec<Located<SemanticError>>> {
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

    fn default_unresolved_literals(&mut self, ast: &mut [Stmt]) {
        for stmt in ast {
            match &mut stmt.kind {
                StmtKind::Expr(expr) => self.default_unresolved_in_expr(expr),
                StmtKind::If { cond, .. } | StmtKind::While(cond, _) => {
                    self.default_unresolved_in_expr(cond);
                }
                StmtKind::Return(Some(expr)) => self.default_unresolved_in_expr(expr),
                StmtKind::For { cond, inc, .. } => {
                    self.default_unresolved_in_expr(cond);
                    self.default_unresolved_in_expr(inc);
                }
                _ => (),
            }
        }
    }

    fn default_unresolved_in_expr(&mut self, expr: &mut Expr) {
        match &mut expr.kind {
            ExprKind::BinOp(op) => {
                self.default_unresolved_in_expr(&mut op.lhs);
                self.default_unresolved_in_expr(&mut op.rhs);
            }
            ExprKind::UnaryOp(op) => {
                self.default_unresolved_in_expr(&mut op.rhs);
            }
            ExprKind::Call(call_expr) => {
                for arg in call_expr.args.iter_mut() {
                    self.default_unresolved_in_expr(arg);
                }
            }
            ExprKind::Index(array, index) => {
                self.default_unresolved_in_expr(array);
                self.default_unresolved_in_expr(index);
            }
            ExprKind::Ternary { cond, then, r#else } => {
                self.default_unresolved_in_expr(cond);
                self.default_unresolved_in_expr(then);
                self.default_unresolved_in_expr(r#else);
            }
            ExprKind::StructInstantiation(struct_inst_expr) => {
                for (_, field_expr) in struct_inst_expr.fields.iter_mut() {
                    self.default_unresolved_in_expr(field_expr);
                }
            }
            ExprKind::Access(lhs, _) => {
                self.default_unresolved_in_expr(lhs);
            }
            ExprKind::Literal(_) => {
                let name = match expr.ty.get_kind(&self.type_store) {
                    TypeKind::UnresolvedLiteral(LiteralType::Int) => "Int",
                    TypeKind::UnresolvedLiteral(LiteralType::Float) => "Float",
                    TypeKind::UnresolvedLiteral(LiteralType::Bool) => "Bool",
                    _ => return,
                };
                if let Some(ty) = self.symbol_table.lookup(&Symbol::intern(name)).copied() {
                    let target = self.convert_definition_to_instance(&ty);
                    self.coerce_expr_error(expr, &target);
                } else {
                    self.report_error_and_set_invalid(
                        SemanticError::InvalidType {
                            message: name.into(),
                        },
                        expr,
                    );
                }
            }
            ExprKind::Tuple(tuple) => {
                for ex in tuple.iter_mut() {
                    self.default_unresolved_in_expr(ex);
                }

                // Rebuild tuple type so it matches the updated children
                let new_elem_ids: Vec<_> = tuple.iter().map(|e| e.ty.get_id()).collect();
                let new_tuple_kind = TypeKind::Tuple(new_elem_ids);
                let new_tuple_id = self.type_store.add(new_tuple_kind);
                expr.ty = Type::new(new_tuple_id, expr.ty.span);
            }
            _ => (),
        }
    }

    fn do_analysis(
        &mut self,
        ast: &mut Vec<Stmt>,
        resolving: &mut HashSet<Symbol>,
    ) -> Result<(), Vec<Located<SemanticError>>> {
        self.symbol_table.enter_scope();

        self.analysis_depth += 1;
        self.extract_generic_methods(ast);
        self.register_scope_names(ast)?;
        self.capture_aliases(ast);
        ast.retain(|stmt| !self.register_template(stmt));
        for stmt in ast.iter() {
            self.register_struct_types(stmt);
        }

        self.populate_declarations(ast, resolving)?;

        // Pass 3: Analyze statements and expressions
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
                    return Err(vec![Located::new(
                        SemanticError::InvalidOperation {
                            message: "Generic specialization exceeded 64 nested levels".into(),
                        },
                        self.pending_stmts[0].0.span,
                    )]);
                }
                for (mut stmt, binding) in std::mem::take(&mut self.pending_stmts) {
                    // Constructors can first appear inside a scope that has since closed.
                    if let (StmtKind::Struct(def), Some(ty)) = (&stmt.kind, binding) {
                        self.symbol_table.add_symbol(def.name, ty);
                    }
                    self.analyze_stmt(&mut stmt, resolving)?;
                    ast.push(stmt);
                }
            }
        }
        self.default_unresolved_literals(ast);
        self.analysis_depth -= 1;

        self.symbol_table.exit_scope();

        Ok(())
    }

    fn register_scope_names(
        &mut self,
        statements: &[Stmt],
    ) -> Result<(), Vec<Located<SemanticError>>> {
        let mut declarations = HashSet::new();
        for stmt in statements {
            let name = match &stmt.kind {
                StmtKind::Struct(def) => Some(def.name),
                StmtKind::Protocol(def) => Some(def.name),
                StmtKind::Type(_, (name, _), _) => Some(*name),
                StmtKind::Fn(f) => Some(f.borrow().prototype.name),
                _ => None,
            };
            if let Some(name) = name
                && !declarations.insert(name)
            {
                return Err(vec![Located::new(
                    SemanticError::InvalidTypeDeclaration {
                        message: format!("Duplicate declaration of {name}"),
                    },
                    stmt.span,
                )]);
            }
            self.register_names(stmt);
        }
        Ok(())
    }

    fn register_names(&mut self, stmt: &Stmt) {
        if let StmtKind::Struct(def) = &stmt.kind {
            let mut cases = HashSet::new();
            for case in &def.cases {
                if !cases.insert(case) || cases.len() > 256 {
                    self.errors.push(Located::new(
                        SemanticError::InvalidTypeDeclaration {
                            message: if cases.len() > 256 {
                                "Enums support at most 256 cases".into()
                            } else {
                                format!("Duplicate case {case}")
                            },
                        },
                        stmt.span,
                    ));
                    break;
                }
            }
        }

        match &stmt.kind {
            StmtKind::Type(_, (name, target), params) => {
                let binding = self.declare_alias(*name, params, *target, None, stmt.span);
                self.symbol_table.add_symbol(*name, binding);
            }
            StmtKind::Prototype(p) => {
                let p = p.borrow();
                let p_ty_rc = Rc::new(p.function_type(None));
                self.symbol_table.add_symbol(
                    p.name,
                    Type::new(self.type_store.add(TypeKind::Function(p_ty_rc)), p.ty.span),
                );
            }
            StmtKind::Fn(f) => {
                let f = f.borrow();
                let fn_ty_rc: Rc<FunctionType> = Rc::new(f.prototype.function_type(None));
                self.symbol_table.add_symbol(
                    f.prototype.name,
                    Type::new(
                        self.type_store.add(TypeKind::Function(fn_ty_rc)),
                        f.prototype.ty.span,
                    ),
                );
            }
            StmtKind::Struct(uncomp_composite_ty) => {
                let composite_type_def: Rc<RefCell<SyntaxCompositeType>> =
                    Rc::new(RefCell::new(uncomp_composite_ty.clone().into()));

                self.symbol_table.add_symbol(
                    uncomp_composite_ty.name,
                    Type::new(
                        self.type_store
                            .add(TypeKind::CompositeDefinition(composite_type_def.clone())),
                        stmt.span,
                    ),
                );
            }
            StmtKind::Protocol(uncomp_protocol) => {
                let mut seen = HashSet::new();
                for name in &uncomp_protocol.associated_types {
                    if !seen.insert(name) {
                        self.errors.push(Located::new(
                            SemanticError::InvalidTypeDeclaration {
                                message: format!("Duplicate associated type {name}"),
                            },
                            stmt.span,
                        ));
                    }
                }
                let protocol_def: Rc<RefCell<ProtocolType>> =
                    Rc::new(RefCell::new(uncomp_protocol.clone().into()));

                self.symbol_table.add_symbol(
                    uncomp_protocol.name,
                    Type::new(
                        self.type_store
                            .add(TypeKind::Protocol(protocol_def.clone())),
                        stmt.span,
                    ),
                );
            }
            _ => (),
        }
    }

    fn resolve_signature(&mut self, prototype: &Prototype, resolving: &mut HashSet<Symbol>) {
        if prototype.is_extern
            && prototype
                .modes
                .iter()
                .any(|mode| *mode != syntax::ast::ParamMode::Borrow)
        {
            self.errors.push(Located::new(
                SemanticError::InvalidPrototype {
                    message: "External functions only support borrowed parameters".into(),
                },
                prototype.ty.span,
            ));
        }
        for (_, ty) in &prototype.args {
            self.resolve_type(ty, &None, resolving);
        }
        self.resolve_type(&prototype.ty, &None, resolving);
    }

    fn register_struct_types(&mut self, stmt: &Stmt) {
        let StmtKind::Struct(uncomp_ty) = &stmt.kind else {
            return;
        };
        let ty = self.symbol_table.lookup(&uncomp_ty.name).unwrap();
        let TypeKind::CompositeDefinition(cp) = ty.get_kind(&self.type_store) else {
            return;
        };
        // Register witnesses before resolving signatures, including forward references.
        let cp = cp.clone();
        let alias_scope = uncomp_ty
            .body
            .iter()
            .any(|member| matches!(member.kind, StmtKind::Type(..)))
            .then(|| Rc::new(self.symbol_table.clone()));
        for member in &uncomp_ty.body {
            if let StmtKind::Type(_, (name, target), params) = &member.kind {
                let binding =
                    self.declare_alias(*name, params, *target, Some(cp.clone()), member.span);
                self.aliases.get_mut(&binding.get_id()).unwrap().scope = alias_scope.clone();
                if cp.borrow_mut().types.insert(*name, binding).is_some() {
                    self.errors.push(Located::new(
                        SemanticError::InvalidTypeDeclaration {
                            message: format!("Duplicate associated type {name}"),
                        },
                        member.span,
                    ));
                }
            }
        }
        for conformance in &uncomp_ty.conformances {
            if conformance.as_str() == "Copyable" {
                self.errors.push(Located::new(SemanticError::InvalidTypeDeclaration {
                    message: "Copyable is inferred from stored fields and cannot be declared explicitly".into(),
                }, stmt.span));
                continue;
            }
            if let Some(proto_ty) = self.symbol_table.lookup(conformance) {
                if let TypeKind::Protocol(protocol) = proto_ty.get_kind(&self.type_store).clone() {
                    cp.borrow_mut().conformances.push(protocol);
                } else {
                    self.errors.push(Located::new(
                        SemanticError::NotAProtocol {
                            name: conformance.to_string(),
                        },
                        stmt.span,
                    ));
                }
            } else {
                self.errors.push(Located::new(
                    SemanticError::ProtocolNotFound {
                        name: conformance.to_string(),
                    },
                    stmt.span,
                ));
            }
        }
    }

    // A signature may refer to a struct whose fields have not been resolved
    // yet. Structural constraints must see the entire declaration group.
    fn populate_declarations(
        &mut self,
        statements: &[Stmt],
        resolving: &mut HashSet<Symbol>,
    ) -> Result<(), Vec<Located<SemanticError>>> {
        self.deferred_copy_checks = Some(Vec::new());
        for stmt in statements {
            self.populate_members(stmt, resolving);
        }
        for (parameter, arg, span) in self.deferred_copy_checks.take().unwrap() {
            self.check_copy_bound(parameter, arg, span)
                .map_err(|e| vec![e])?;
        }
        Ok(())
    }

    fn populate_members(&mut self, stmt: &Stmt, resolving: &mut HashSet<Symbol>) {
        match &stmt.kind {
            StmtKind::Fn(f) => self.resolve_signature(&f.borrow().prototype, resolving),
            StmtKind::Prototype(p) => self.resolve_signature(&p.borrow(), resolving),
            StmtKind::Struct(uncomp_ty) => {
                let Some(TypeKind::CompositeDefinition(cp)) = self
                    .symbol_table
                    .lookup(&uncomp_ty.name)
                    .map(|ty| ty.get_kind(&self.type_store).clone())
                else {
                    self.errors.push(Located::new(
                        SemanticError::Redeclaration {
                            name: uncomp_ty.name.to_string(),
                        },
                        stmt.span,
                    ));
                    return;
                };

                for stmt in &uncomp_ty.body {
                    match &stmt.kind {
                        StmtKind::VarDecl(field_name, is_mut, field_ty, _) => {
                            self.resolve_type(field_ty, &Some(cp.clone()), resolving);
                            if !uncomp_ty.cases.is_empty()
                                && matches!(field_ty.get_kind(&self.type_store), TypeKind::Nil)
                            {
                                self.errors.push(enums::invalid(
                                    field_ty.span,
                                    "Nil cannot be a payload. Declare a case without parentheses",
                                ));
                            }
                            cp.borrow_mut()
                                .fields
                                .push((*field_name, *field_ty, *is_mut));
                        }
                        StmtKind::Fn(f) => {
                            let method = f.borrow();
                            for (_, param) in &method.prototype.args {
                                self.resolve_type(param, &Some(cp.clone()), resolving);
                            }
                            if let Some((name, ty)) = method.prototype.args.first()
                                && name.as_str() == "self"
                                && !matches!(ty.get_kind(&self.type_store), TypeKind::CompositeDefinition(owner) if Rc::ptr_eq(owner,&cp))
                            {
                                self.errors.push(Located::new(
                                    SemanticError::InvalidTypeDeclaration {
                                        message: "Receiver type must match the enclosing struct"
                                            .into(),
                                    },
                                    ty.span,
                                ));
                            }
                            self.resolve_type(&method.prototype.ty, &Some(cp.clone()), resolving);

                            let fn_ty = Rc::new(f.borrow().function_type(Some(cp.clone())));

                            cp.borrow_mut()
                                .methods
                                .push((f.borrow().prototype.name, fn_ty));
                        }
                        StmtKind::Prototype(f) => {
                            self.resolve_type(&f.borrow().ty, &Some(cp.clone()), resolving);

                            let fn_ty = Rc::new(f.borrow().function_type(Some(cp.clone())));

                            cp.borrow_mut().methods.push((f.borrow().name, fn_ty));
                        }
                        StmtKind::Type(_, (name, _), params) => {
                            if params.is_empty() {
                                self.resolve_member_type(&cp, *name, resolving);
                            }
                        }
                        i => unreachable!("{}", i),
                    }
                }
            }
            _ => (),
        }
    }

    // Resolving Self redirects a type ID. Never redirect the shared
    // protocol declaration to its first conforming type.
    fn requirement_type(
        &mut self,
        ty: Type,
        cp: &Rc<RefCell<SyntaxCompositeType>>,
        resolving: &mut HashSet<Symbol>,
    ) -> Type {
        // Nested tuple and generic arguments also have mutable occurrence IDs.
        let local = self.substitute_type(&ty, &HashMap::new());
        self.resolve_type(&local, &Some(cp.clone()), resolving);
        local
    }

    fn check_conformance(
        &mut self,
        cp: &Rc<RefCell<SyntaxCompositeType>>,
        resolving: &mut HashSet<Symbol>,
        span: SimpleSpan,
    ) -> Result<(), Vec<Located<SemanticError>>> {
        let protocols = cp.borrow().conformances.to_vec();

        for protocol in &protocols {
            let mut missing = false;
            for name in &protocol.borrow().associated_types {
                if !cp.borrow().types.contains_key(name) {
                    missing = true;
                    self.errors.push(Located::new(
                        SemanticError::InvalidTypeDeclaration {
                            message: format!(
                                "{} is missing associated type {name} required by {}",
                                cp.borrow().name,
                                protocol.borrow().name
                            ),
                        },
                        span,
                    ));
                }
            }
            if missing {
                continue;
            }
            for required_method in &protocol.borrow().methods {
                let mut found = false;
                for provided_method in &cp
                    .borrow()
                    .methods
                    .iter()
                    .map(|m| m.1.clone())
                    .collect::<Vec<_>>()
                {
                    if required_method.name.as_str() == provided_method.name.as_str() {
                        if required_method.params.len() == provided_method.params.len()
                            && required_method.modes != provided_method.modes
                        {
                            self.errors.push(Located::new(
                                SemanticError::InvalidPrototype {
                                    message: format!(
                                        "Parameter ownership must match protocol method {}",
                                        required_method.name
                                    ),
                                },
                                span,
                            ));
                        }
                        if required_method.params.len() != provided_method.params.len() {
                            self.errors.push(Located::new(
                                SemanticError::MismatchedArgumentCount {
                                    expected: required_method.params.len(),
                                    found: provided_method.params.len(),
                                },
                                span,
                            ));
                        }

                        for ((_, required), (_, provided_param_ty)) in
                            required_method.params.iter().zip(&provided_method.params)
                        {
                            let required_param_ty = self.requirement_type(*required, cp, resolving);

                            if !self.type_store.equivalent(
                                required_param_ty.get_kind(&self.type_store),
                                provided_param_ty.get_kind(&self.type_store),
                            ) {
                                self.errors.push(Located::new(
                                    SemanticError::TypeMismatch {
                                        expected: format!(
                                            "{}",
                                            required_param_ty.get_kind(&self.type_store)
                                        ),
                                        found: format!(
                                            "{}",
                                            provided_param_ty.get_kind(&self.type_store)
                                        ),
                                    },
                                    span,
                                ));
                            }
                        }

                        let required_return =
                            self.requirement_type(required_method.return_type, cp, resolving);

                        if !self.type_store.equivalent(
                            required_return.get_kind(&self.type_store),
                            provided_method.return_type.get_kind(&self.type_store),
                        ) {
                            self.errors.push(Located::new(
                                SemanticError::TypeMismatch {
                                    expected: format!(
                                        "{}",
                                        required_return.get_kind(&self.type_store)
                                    ),
                                    found: format!(
                                        "{}",
                                        provided_method.return_type.get_kind(&self.type_store)
                                    ),
                                },
                                span,
                            ));
                        }

                        found = true;
                        break;
                    }
                }

                if !found {
                    self.errors.push(Located::new(
                        SemanticError::MethodNotFound {
                            struct_name: cp.borrow().name.to_string(),
                            method_name: required_method.name.to_string(),
                        },
                        span,
                    ));
                }
            }
        }
        Ok(())
    }

    fn convert_definition_to_instance(&mut self, ty: &Type) -> Type {
        match self.type_store.get(ty.get_id()).clone() {
            TypeKind::CompositeDefinition(comp_def) => {
                let new_extern_id = self
                    .type_store
                    .add(TypeKind::CompositeInstance(comp_def.clone()));

                Type::new(new_extern_id, ty.span)
            }
            TypeKind::Tuple(items) => {
                let items = items
                    .iter()
                    .map(|i| {
                        let ty = Type::new_dummy(*i, self.file_id);
                        let ty = self.convert_definition_to_instance(&ty);
                        ty.get_id()
                    })
                    .collect::<Vec<_>>();

                let ty_id = self.type_store.add(TypeKind::Tuple(items));
                Type::new(ty_id, ty.span)
            }
            _ => *ty,
        }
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
                let ty = self.convert_definition_to_instance(&Type::new(*id, to_ty.span));
                if !self.coerce_expr(value, &ty) {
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
        let TypeKind::CompositeInstance(def) = target else {
            return false;
        };
        if !def
            .borrow()
            .conformances
            .iter()
            .any(|p| p.borrow().name.as_str() == protocol)
        {
            return false;
        }
        let Some(inner_ty) = def
            .borrow()
            .methods
            .iter()
            .find(|(name, f)| name.as_str() == "init" && f.params.len() == 1)
            .map(|(_, f)| f.params[0].1)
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
            self.errors.push(Located::new(
                SemanticError::TypeMismatch {
                    expected: self.type_store.describe(to_ty.get_kind(&self.type_store)),
                    found: self.type_store.describe(expr.ty.get_kind(&self.type_store)),
                },
                expr.span,
            ));
        }
    }

    fn convert_condition<'e>(&mut self, cond: &'e mut Expr) -> &'e mut Expr {
        let target_ty = *self.symbol_table.lookup(&Symbol::intern("Bool")).unwrap();
        let target_ty = self.convert_definition_to_instance(&target_ty);
        self.coerce_expr_error(cond, &target_ty);
        cond
    }

    fn analyze_stmt(
        &mut self,
        stmt: &mut Stmt,
        resolving: &mut HashSet<Symbol>,
    ) -> Result<(), Vec<Located<SemanticError>>> {
        match &mut stmt.kind {
            StmtKind::If { cond, body, r#else } => {
                self.analyze_expr(cond, resolving);
                self.convert_condition(cond);

                self.do_analysis(body, resolving)?;
                if let Some(other) = r#else.as_deref_mut() {
                    if let StmtKind::Else(block) = &mut other.kind {
                        self.do_analysis(block, resolving)?;
                    } else {
                        self.analyze_stmt(other, resolving)?;
                    }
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
                let result = (|| {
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
                    return Err(vec![Located::new(
                        SemanticError::InvalidReturnStatement {
                            message: "Return outside a function".into(),
                        },
                        stmt.span,
                    )]);
                };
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
                    self.errors.push(Located::new(
                        SemanticError::InvalidReturnType {
                            expected: self.type_store.describe(target.get_kind(&self.type_store)),
                            found,
                        },
                        span,
                    ));
                }
            }
            StmtKind::VarDecl(name, _is_mut, ty, initializer) => {
                if let Some(expr) = initializer {
                    if ty.get_kind(&self.type_store) == &TypeKind::Unknown {
                        self.analyze_expr(expr, resolving);
                        // An unannotated binding has no expected type. Resolve its
                        // literals now so later reads see a concrete value.
                        self.default_unresolved_in_expr(expr);
                        self.type_store.set(ty.get_id(), expr.ty.get_id());
                    } else {
                        // An explicit type was provided. Check if the initializer can be coerced.
                        self.resolve_type(ty, &None, resolving);
                        let ty = self.convert_definition_to_instance(ty);
                        self.analyze_expected(expr, ty, resolving);
                        self.coerce_expr_error(expr, &ty);
                        self.default_unresolved_in_expr(expr);
                    }
                } else {
                    // A declaration without an initializer must have an explicit type.
                    self.resolve_type(ty, &None, resolving);
                    if ty.get_kind(&self.type_store) == &TypeKind::Unknown {
                        self.errors.push(Located::new(
                            SemanticError::CannotInferType {
                                name: name.to_string(),
                            },
                            ty.span,
                        ));
                    }
                }

                let ty = self.convert_definition_to_instance(ty);

                self.symbol_table.add_symbol(*name, ty);
            }
            StmtKind::Fn(f) => {
                self.symbol_table.enter_scope();

                // Methods also enter here without a standalone declaration pass.
                self.resolve_signature(&f.borrow().prototype, resolving);
                self.register_prototype_args(&f.borrow().prototype);
                self.register_scope_names(&f.borrow().body)?;

                self.capture_aliases(&f.borrow().body);
                for stmt in f.borrow().body.iter() {
                    self.register_struct_types(stmt);
                }
                self.populate_declarations(&f.borrow().body, resolving)?;

                let result = self.convert_definition_to_instance(&f.borrow().prototype.ty);
                let enclosing = self.return_type.replace(result);
                for stmt in f.borrow_mut().body.iter_mut() {
                    self.analyze_stmt(stmt, resolving)?;
                }
                self.return_type = enclosing;
                self.default_unresolved_literals(&mut f.borrow_mut().body);

                self.symbol_table.exit_scope();
            }
            StmtKind::Struct(uncomp_composite_ty) => {
                let owner = self.symbol_table.lookup(&uncomp_composite_ty.name).copied();
                let Some((owner, TypeKind::CompositeDefinition(cp))) =
                    owner.map(|ty| (ty, ty.get_kind(&self.type_store).clone()))
                else {
                    return Err(vec![Located::new(
                        SemanticError::Redeclaration {
                            name: uncomp_composite_ty.name.to_string(),
                        },
                        stmt.span,
                    )]);
                };
                self.symbol_table.enter_scope();
                self.symbol_table.add_symbol(Symbol::intern("Self"), owner);
                for (&name, &ty) in &cp.borrow().types {
                    self.symbol_table.add_symbol(name, ty);
                }
                for member in &mut uncomp_composite_ty.body {
                    if !matches!(member.kind, StmtKind::Type(..)) {
                        self.analyze_stmt(member, resolving)?;
                    }
                }
                self.symbol_table.exit_scope();
                self.check_conformance(&cp, resolving, stmt.span)?;
            }
            StmtKind::Expr(expr) => {
                self.analyze_expr(expr, resolving);
            }
            StmtKind::Prototype(ref_cell) => {
                self.resolve_signature(&ref_cell.borrow(), resolving);
            }
            StmtKind::Type(_, (name, _), params) => {
                if params.is_empty()
                    && let Some(&binding) = self.symbol_table.lookup(name)
                {
                    self.resolve_alias(binding, &[], stmt.span, resolving);
                }
            }
            StmtKind::ExternBlock(stmts) => {
                for stmt in stmts {
                    self.analyze_stmt(stmt, resolving)?;
                }
            }
            StmtKind::GlobalDecl((_, ty)) => {
                self.resolve_type(ty, &None, resolving);
            }
            StmtKind::Else(..) => unreachable!(),
            _ => (),
        }
        Ok(())
    }

    fn register_prototype_args(&mut self, prototype: &Prototype) {
        for (name, ty) in &prototype.args {
            let ty = self.convert_definition_to_instance(ty);
            self.symbol_table.add_symbol(*name, ty);
        }
    }

    fn report_error_and_set_invalid(&mut self, error: SemanticError, expr: &Expr) {
        self.errors.push(Located::new(error, expr.span));
        let invalid_id = self.type_store.add(TypeKind::Invalid);
        self.type_store.set(expr.ty.get_id(), invalid_id);
    }

    fn analyze_callee(&mut self, callee: &mut Expr, resolving: &mut HashSet<Symbol>) {
        // A direct call names a declaration; using that same name as an
        // ordinary expression materializes a checked function address.
        if let ExprKind::Variable(name) = callee.kind
            && let Some(&ty) = self.symbol_table.lookup(&name)
            && matches!(ty.get_kind(&self.type_store), TypeKind::Function(_))
            && !self.function_templates.contains_key(&ty.get_id())
        {
            self.type_store.set(callee.ty.get_id(), ty.get_id());
        } else {
            self.analyze_expr(callee, resolving);
        }
    }

    fn analyze_expr<'a>(
        &mut self,
        expr: &'a mut Expr,
        resolving: &mut HashSet<Symbol>,
    ) -> &'a Type {
        if let Some((name, case)) = self.enum_call(expr) {
            if let Err(error) = self.construct_case(expr, name, case, resolving) {
                self.report_error_and_set_invalid(error.value, expr);
            }
            return &expr.ty;
        }
        match &mut expr.kind {
            ExprKind::Closure(function) => {
                let function = function.clone();
                if function
                    .borrow()
                    .prototype
                    .args
                    .iter()
                    .any(|(_, ty)| ty.get_kind(&self.type_store) == &TypeKind::Unknown)
                {
                    self.report_error_and_set_invalid(
                        SemanticError::InvalidOperation {
                            message: "Cannot infer closure parameters without an expected fn type; add type annotations".into(),
                        },
                        expr,
                    );
                    return &expr.ty;
                }
                {
                    let mut f = function.borrow_mut();
                    if f.prototype.ty.get_kind(&self.type_store) == &TypeKind::Unknown {
                        let id = self.type_store.add(TypeKind::Nil);
                        f.prototype.ty = Type::new(id, f.prototype.ty.span);
                    }
                }
                let outer_symbols = self.symbol_table.clone();
                let outer_return = self.return_type;
                let result = self.analyze_stmt(
                    &mut Stmt::new(StmtKind::Fn(function.clone()), expr.span),
                    resolving,
                );
                self.symbol_table = outer_symbols;
                self.return_type = outer_return;
                if let Err(errors) = result {
                    self.errors.extend(errors);
                    let invalid = self.type_store.add(TypeKind::Invalid);
                    self.type_store.set(expr.ty.get_id(), invalid);
                    return &expr.ty;
                }
                let f = function.borrow();
                let id = self.type_store.add(TypeKind::Callable(
                    f.prototype.args.iter().map(|(_, ty)| ty.get_id()).collect(),
                    f.prototype.ty.get_id(),
                ));
                self.type_store.set(expr.ty.get_id(), id);
            }

            ExprKind::Match(m) => match self.check_match(m, expr.ty, expr.span, resolving) {
                Ok(ty) => expr.ty = ty,
                Err(err) => self.report_error_and_set_invalid(err.value, expr),
            },
            ExprKind::Literal(syntax::ast::Literal::Str(text)) => {
                let string = self.symbol_table.lookup(&Symbol::intern("String")).copied();
                if let Some(ty) = string
                    && let TypeKind::CompositeDefinition(def) =
                        ty.get_kind(&self.type_store).clone()
                    && let Some(storage) =
                        self.resolve_member_type(&def, Symbol::intern("Storage"), resolving)
                {
                    let bytes = Expr {
                        kind: ExprKind::Literal(syntax::ast::Literal::Str(std::mem::take(text))),
                        ty: self.convert_definition_to_instance(&storage),
                        span: expr.span,
                    };
                    expr.kind = ExprKind::Record(vec![(Symbol::intern("bytes"), bytes)]);
                    expr.ty = self.convert_definition_to_instance(&ty);
                } else {
                    self.report_error_and_set_invalid(
                        SemanticError::InvalidType {
                            message: "String.Storage".into(),
                        },
                        expr,
                    );
                }
            }
            ExprKind::Literal(lit) => {
                let literal_type = lit.literal_type(expr.span, &mut self.type_store);
                self.resolve_type(&literal_type, &None, resolving);

                self.type_store.set(expr.ty.get_id(), literal_type.get_id());
            }
            ExprKind::Variable(name) => {
                if let Some(ty) = self.symbol_table.lookup(name) {
                    if self.function_templates.contains_key(&ty.get_id()) {
                        self.report_error_and_set_invalid(
                            SemanticError::InvalidOperation {
                                message: format!("Generic function {name} requires a direct call"),
                            },
                            expr,
                        );
                        return &expr.ty;
                    }
                    let new_ty = *ty;
                    if self.aliases.contains_key(&new_ty.get_id()) {
                        self.report_error_and_set_invalid(
                            SemanticError::InvalidOperation {
                                message: format!("Type alias {name} is not a value"),
                            },
                            expr,
                        );
                        return &expr.ty;
                    }
                    let new_ty = if matches!(new_ty.get_kind(&self.type_store), TypeKind::Named(_))
                    {
                        *self.resolve_type(&new_ty, &None, resolving)
                    } else {
                        new_ty
                    };
                    if let TypeKind::Function(decl) = new_ty.get_kind(&self.type_store) {
                        if decl.borrows_result
                            || decl.buffer_op.is_some()
                            || decl
                                .modes
                                .iter()
                                .any(|m| *m != syntax::ast::ParamMode::Borrow)
                        {
                            self.report_error_and_set_invalid(
                                SemanticError::InvalidOperation {
                                    message: "Function values require borrowed parameters and an owned result".into(),
                                },
                                expr,
                            );
                            return &expr.ty;
                        }
                        let kind = TypeKind::Callable(
                            decl.params.iter().map(|(_, ty)| ty.get_id()).collect(),
                            decl.return_type.get_id(),
                        );
                        let id = self.type_store.add(kind);
                        expr.kind = ExprKind::FunctionValue(*name);
                        self.type_store.set(expr.ty.get_id(), id);
                        return &expr.ty;
                    }
                    self.type_store.set(expr.ty.get_id(), new_ty.get_id());
                } else {
                    self.report_error_and_set_invalid(
                        SemanticError::UndeclaredVariable {
                            name: name.to_string(),
                        },
                        expr,
                    );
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
                    self.analyze_expected(&mut op.rhs, op.lhs.ty, resolving);
                    self.coerce_expr_error(&mut op.rhs, &op.lhs.ty);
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
                            self.report_error_and_set_invalid(err.value, expr);
                            return &expr.ty;
                        }
                    };
                    let result = self.convert_definition_to_instance(&method.return_type);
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
                            || matches!(operand, TypeKind::CompositeInstance(def) if def.borrow().name.as_str() == "Float")
                        {
                            "Float"
                        } else {
                            "Int"
                        }
                    }
                };
                if let Some(def) = self.symbol_table.lookup(&Symbol::intern(name)).copied() {
                    let target = self.convert_definition_to_instance(&def);
                    self.coerce_expr_error(&mut op.rhs, &target);
                    self.type_store.set(expr.ty.get_id(), target.get_id());
                } else {
                    self.report_error_and_set_invalid(
                        SemanticError::InvalidType {
                            message: name.into(),
                        },
                        expr,
                    );
                }
            }
            ExprKind::Call(call_expr) => {
                if let Some(result) = self.buffer_call(call_expr, expr.span, resolving) {
                    match result {
                        Ok(ty) => expr.ty = ty,
                        Err(error) => self.report_error_and_set_invalid(error.value, expr),
                    }
                    return &expr.ty;
                }
                let analyzed = match self.specialize_call(call_expr, expr.span, resolving) {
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
                        SemanticError::InvalidCallExpression {
                            message: "Expected a callable value".into(),
                        },
                        expr,
                    );
                    return &expr.ty;
                };
                if call_expr.generic_args.is_some() {
                    self.report_error_and_set_invalid(
                        SemanticError::NotAGenericType {
                            name: function.name.to_string(),
                        },
                        expr,
                    );
                    return &expr.ty;
                }
                let mut params = function.params.as_slice();
                if function.parent.is_some() && !function.is_static {
                    let (Some(((_, receiver_ty), rest)), ExprKind::Access(receiver, _)) =
                        (params.split_first(), &mut call_expr.callee.kind)
                    else {
                        self.report_error_and_set_invalid(
                            SemanticError::InvalidCallExpression {
                                message: "Missing method receiver".into(),
                            },
                            expr,
                        );
                        return &expr.ty;
                    };
                    let target = self.convert_definition_to_instance(receiver_ty);
                    self.coerce_expr_error(receiver, &target);
                    params = rest;
                }
                if params.len() != call_expr.args.len() {
                    self.report_error_and_set_invalid(
                        SemanticError::MismatchedArgumentCount {
                            expected: params.len(),
                            found: call_expr.args.len(),
                        },
                        expr,
                    );
                    return &expr.ty;
                }
                for (index, (arg, (_, param))) in call_expr.args.iter_mut().zip(params).enumerate()
                {
                    let target = self.convert_definition_to_instance(param);
                    if !analyzed.contains(&index) {
                        self.analyze_expected(arg, target, resolving);
                    }
                    self.coerce_expr_error(arg, &target);
                }
                let result = self.convert_definition_to_instance(&function.return_type);
                self.type_store.set(expr.ty.get_id(), result.get_id());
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
                    self.analyze_expr(then, resolving);
                    self.default_unresolved_in_expr(then);
                    self.analyze_expected(r#else, then.ty, resolving);
                    self.coerce_expr_error(r#else, &then.ty);
                    self.type_store.set(expr.ty.get_id(), then.ty.get_id());
                } else {
                    self.analyze_expected(then, expected, resolving);
                    self.analyze_expected(r#else, expected, resolving);
                    self.coerce_expr_error(then, &expected);
                    self.coerce_expr_error(r#else, &expected);
                }
            }
            ExprKind::Array(items) => {
                match self.array_literal(items, expr.ty, expr.span, resolving) {
                    Ok(ty) => expr.ty = ty,
                    Err(error) => self.report_error_and_set_invalid(error.value, expr),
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
                    Err(err) => self.report_error_and_set_invalid(err.value, expr),
                }
            }
            ExprKind::Access(lhs, _) => {
                self.analyze_expr(lhs, resolving);
                self.resolve_access(expr, resolving);
            }
            _ => {
                let new_extern_id = self.type_store.add(TypeKind::Nil);
                self.type_store.set(expr.ty.get_id(), new_extern_id);
            }
        }

        if let TypeKind::Unknown = expr.ty.get_kind(&self.type_store) {
            self.report_error_and_set_invalid(
                SemanticError::CannotInferType {
                    name: expr.to_string(),
                },
                expr,
            );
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
        if matches!(lhs_ty.get_kind(&self.type_store), TypeKind::CompositeInstance(d) | TypeKind::CompositeDefinition(d) if !d.borrow().cases.is_empty())
        {
            self.report_error_and_set_invalid(
                SemanticError::InvalidAccessExpression {
                    message: "Use match to access an enum payload".into(),
                },
                expr,
            );
            return;
        }
        if !self.type_store.is_stdlib_file(expr.span.file_id)
            && let TypeKind::CompositeInstance(def) = lhs_ty.get_kind(&self.type_store)
            && matches!(
                (def.borrow().name.as_str(), field_name.as_str()),
                ("Int" | "Float" | "Bool", "value") | ("String", "bytes")
            )
        {
            self.report_error_and_set_invalid(
                SemanticError::InvalidAccessExpression {
                    message: "Primitive storage is private to the standard library".into(),
                },
                expr,
            );
            return;
        }
        if let TypeKind::CompositeInstance(def) = lhs_ty.get_kind(&self.type_store).clone()
            && let Some(element) = self.type_store.array_element(def.borrow().name)
        {
            if matches!(field_name.as_str(), "storage" | "count" | "reserved")
                && !self.type_store.is_stdlib_file(expr.span.file_id)
            {
                self.report_error_and_set_invalid(
                    SemanticError::InvalidAccessExpression {
                        message: "Array storage is private".into(),
                    },
                    expr,
                );
                return;
            }
            if field_name.as_str() == "[]"
                && self.type_store.requires_drop(element)
                && let Some((_, method)) = def
                    .borrow()
                    .methods
                    .iter()
                    .find(|(name, _)| name == field_name)
            {
                let mut getter = (**method).clone();
                getter.borrows_result = true;
                expr.ty = Type::new(
                    self.type_store.add(TypeKind::Function(Rc::new(getter))),
                    expr.span,
                );
                return;
            }
            if !self.type_store.is_stdlib_file(expr.span.file_id)
                && matches!(field_name.as_str(), "clone" | "push")
                && !self.type_store.is_copyable(element)
            {
                self.report_error_and_set_invalid(
                    SemanticError::InvalidOperation {
                        message: "This array operation requires copyable elements".into(),
                    },
                    expr,
                );
                return;
            }
        }
        match self.type_store.get(lhs_ty.get_id()).clone() {
            TypeKind::CompositeInstance(composite_type) => {
                if let Some((_, field_ty, _)) = composite_type
                    .borrow()
                    .fields
                    .iter()
                    .find(|(name, _, _)| name == field_name)
                {
                    self.resolve_type(field_ty, &None, resolving);
                    let value_ty = self.convert_definition_to_instance(field_ty);
                    self.type_store.set(expr.ty.get_id(), value_ty.get_id());
                } else if let Some((_, method_ty)) = composite_type
                    .borrow()
                    .methods
                    .iter()
                    .find(|f| f.0 == *field_name)
                {
                    if !method_ty.is_pub {
                        self.report_error_and_set_invalid(
                            SemanticError::InvalidAccessExpression {
                                message: "Cannot access a non public field".to_string(),
                            },
                            expr,
                        );
                    } else {
                        let fn_ty = self.type_store.add(TypeKind::Function(method_ty.clone()));
                        self.type_store.set(expr.ty.get_id(), fn_ty);
                    }
                } else {
                    let name = composite_type.borrow().name;
                    let error = if self.type_store.abstract_parameters.contains_key(&name) {
                        SemanticError::MissingRequirement {
                            parameter: name.to_string(),
                            member: field_name.to_string(),
                        }
                    } else {
                        SemanticError::FieldNotFound {
                            struct_name: name.to_string(),
                            field_name: field_name.to_string(),
                        }
                    };
                    self.report_error_and_set_invalid(error, expr);
                }
            }
            TypeKind::CompositeDefinition(composite_def) => {
                if composite_def
                    .borrow()
                    .fields
                    .iter()
                    .any(|f| f.0 == *field_name)
                {
                    self.report_error_and_set_invalid(
                        SemanticError::InvalidAccessExpression {
                            message: "Cannot access a non static field".to_string(),
                        },
                        expr,
                    );
                } else if let Some((_, method_ty)) = composite_def
                    .borrow()
                    .methods
                    .iter()
                    .find(|f| f.0 == *field_name)
                {
                    if !method_ty.is_static {
                        self.report_error_and_set_invalid(
                            SemanticError::InvalidAccessExpression {
                                message: "Cannot access a non static field".to_string(),
                            },
                            expr,
                        );
                    } else {
                        let fn_ty = self.type_store.add(TypeKind::Function(method_ty.clone()));
                        self.type_store.set(expr.ty.get_id(), fn_ty);
                    }
                } else if let Some(ty) =
                    self.resolve_member_type(&composite_def, *field_name, resolving)
                {
                    self.type_store.set(expr.ty.get_id(), ty.get_id());
                } else {
                    self.report_error_and_set_invalid(
                        SemanticError::FieldNotFound {
                            struct_name: composite_def.borrow().name.to_string(),
                            field_name: field_name.to_string(),
                        },
                        expr,
                    );
                }
            }
            TypeKind::Tuple(values) => {
                let field_idx = match field_name.as_str().parse::<usize>() {
                    Ok(idx) => idx,
                    Err(_) => {
                        self.report_error_and_set_invalid(
                            SemanticError::InvalidAccessExpression {
                                message: "Cannot index a tuple type with a non-integer".to_string(),
                            },
                            expr,
                        );
                        return;
                    }
                };

                let ret_ty = match values.get(field_idx) {
                    Some(ty) => ty,
                    None => {
                        self.report_error_and_set_invalid(
                            SemanticError::InvalidAccessExpression {
                                message: "Index does not exist on tuple".to_string(),
                            },
                            expr,
                        );
                        return;
                    }
                };

                self.type_store.set(expr.ty.get_id(), *ret_ty);
            }

            i => {
                self.report_error_and_set_invalid(
                    SemanticError::InvalidAccessExpression {
                        message: format!(
                            "cannot access type member on `{}` saw LHS `{}`",
                            lhs_ty.get_kind(&self.type_store),
                            i
                        ),
                    },
                    expr,
                );
            }
        }
    }

    fn analyze_expected(&mut self, expr: &mut Expr, target: Type, resolving: &mut HashSet<Symbol>) {
        if let ExprKind::Closure(f) = &expr.kind
            && let TypeKind::Callable(params, ret) = target.get_kind(&self.type_store)
        {
            let mut f = f.borrow_mut();
            for ((_, ty), &expected) in f.prototype.args.iter_mut().zip(params) {
                if ty.get_kind(&self.type_store) == &TypeKind::Unknown {
                    *ty = Type::new(expected, ty.span);
                }
            }
            if f.prototype.ty.get_kind(&self.type_store) == &TypeKind::Unknown {
                f.prototype.ty = Type::new(*ret, f.prototype.ty.span);
            }
        }

        self.provide_context(expr, target);
        self.analyze_expr(expr, resolving);
    }

    // Supply generic arguments before the initializer's literals default.
    fn provide_context(&mut self, expr: &mut Expr, target: Type) {
        if matches!(
            expr.kind,
            ExprKind::Match(_) | ExprKind::Array(_) | ExprKind::Ternary { .. }
        ) || self.enum_call(expr).is_some()
        {
            expr.ty = Type::new(
                self.type_store
                    .add(target.get_kind(&self.type_store).clone()),
                expr.span,
            );
            return;
        }
        if let ExprKind::Call(call) = &mut expr.kind {
            self.provide_call_context(call, target);
        }
        if let (ExprKind::Tuple(values), TypeKind::Tuple(types)) =
            (&mut expr.kind, target.get_kind(&self.type_store).clone())
        {
            for (value, id) in values.iter_mut().zip(types) {
                self.provide_context(value, Type::new(id, value.span));
            }
        }
        if let (ExprKind::StructInstantiation(inst), TypeKind::CompositeInstance(def)) =
            (&mut expr.kind, target.get_kind(&self.type_store).clone())
            && inst.generic_args.is_none()
            && let Some((origin, args)) = self.type_store.specializations.get(&def.borrow().name)
            && *origin == inst.name
        {
            inst.generic_args = Some(args.clone());
        }
    }

    // Type arguments denote types, whereas an initializer produces instances.
    fn argument_type(&mut self, ty: Type) -> Type {
        let kind = match ty.get_kind(&self.type_store).clone() {
            TypeKind::CompositeInstance(def) => TypeKind::CompositeDefinition(def),
            TypeKind::Tuple(ids) => TypeKind::Tuple(
                ids.into_iter()
                    .map(|id| self.argument_type(Type::new(id, ty.span)).get_id())
                    .collect(),
            ),
            kind => kind,
        };
        Type::new(self.type_store.add(kind), ty.span)
    }

    fn constructor(
        &mut self,
        inst: &mut StructInstantiationExpr,
        span: SimpleSpan,
        resolving: &mut HashSet<Symbol>,
        case: Option<Symbol>,
    ) -> Result<Type, Located<SemanticError>> {
        let missing = || {
            Located::new(
                SemanticError::StructNotFound {
                    name: inst.name.to_string(),
                },
                span,
            )
        };
        if matches!(inst.name.as_str(), "Int" | "Float" | "Bool")
            && !self.type_store.is_stdlib_file(span.file_id)
        {
            return Err(Located::new(
                SemanticError::InvalidOperation {
                    message: format!("Use a literal to initialize {}", inst.name),
                },
                span,
            ));
        }
        if inst.name.as_str() == "String" && !self.type_store.is_stdlib_file(span.file_id) {
            return Err(Located::new(
                SemanticError::InvalidOperation {
                    message: "Use a string literal to initialize String".into(),
                },
                span,
            ));
        }
        if inst.name.as_str() == "Array" && !self.type_store.is_stdlib_file(span.file_id) {
            return Err(Located::new(
                SemanticError::InvalidOperation {
                    message: "Use an array literal to initialize Array".into(),
                },
                span,
            ));
        }
        let mut concrete = self
            .symbol_table
            .lookup(&inst.name)
            .copied()
            .ok_or_else(missing)?;
        let TypeKind::CompositeDefinition(base) = concrete.get_kind(&self.type_store) else {
            return Err(missing());
        };
        let base = base.clone();
        enums::check_constructor(&base.borrow(), case, inst.fields.len(), span)?;
        let mut analyzed = HashSet::new();
        let mut seen = HashSet::new();
        for (name, field) in &inst.fields {
            if !seen.insert(*name) {
                return Err(Located::new(
                    SemanticError::DuplicateStructField {
                        name: name.to_string(),
                    },
                    field.span,
                ));
            }
        }
        if inst.generic_args.is_none()
            && let Some(template) = &base.borrow().template
        {
            let mut args = Vec::new();
            for (param, _) in template.generic_params.iter().flatten() {
                let mut candidates = Vec::new();
                for (name, field) in &mut inst.fields {
                    if template.body.iter().any(|s| {
                        matches!(&s.kind,
                        StmtKind::VarDecl(key, _, ty, _) if key == name &&
                        matches!(ty.get_kind(&self.type_store), TypeKind::Named(n) if n == param))
                    }) {
                        self.analyze_expr(field, resolving);
                        analyzed.insert(*name);
                        candidates.push(field);
                    }
                }
                // Prefer a concrete argument over a literal, independent of field order.
                let Some(index) = candidates
                    .iter()
                    .position(|e| {
                        self.type_store
                            .resolved(e.ty.get_kind(&self.type_store))
                            .is_some()
                    })
                    .or_else(|| (!candidates.is_empty()).then_some(0))
                else {
                    return Err(Located::new(
                        SemanticError::CannotInferType {
                            name: param.to_string(),
                        },
                        span,
                    ));
                };
                let field = &mut candidates[index];
                self.default_unresolved_in_expr(field);
                args.push(self.argument_type(field.ty));
            }
            inst.generic_args = Some(args);
        }
        if let Some(args) = inst.generic_args.take() {
            concrete = self.instantiate_struct(inst.name, &args, span)?;
        }
        let TypeKind::CompositeDefinition(def) = concrete.get_kind(&self.type_store) else {
            return Err(missing());
        };
        inst.name = def.borrow().name;
        let fields = def.borrow().fields.clone();
        for (name, field) in &mut inst.fields {
            let Some((_, ty, _)) = fields.iter().find(|(key, _, _)| key == name) else {
                return Err(Located::new(
                    SemanticError::FieldNotFound {
                        struct_name: inst.name.to_string(),
                        field_name: name.to_string(),
                    },
                    field.span,
                ));
            };
            let target = self.convert_definition_to_instance(ty);
            if !analyzed.contains(name) {
                self.analyze_expected(field, target, resolving);
            }
            self.coerce_expr_error(field, &target);
        }
        Ok(self.convert_definition_to_instance(&concrete))
    }

    fn instantiate_struct(
        &mut self,
        name: Symbol,
        generic_args: &[Type],
        span: SimpleSpan,
    ) -> Result<Type, Located<SemanticError>> {
        // Look up the generic struct definition
        let generic_struct_type = match self.symbol_table.lookup(&name) {
            Some(ty) => *ty,
            None => {
                return Err(Located::new(
                    SemanticError::StructNotFound {
                        name: name.to_string(),
                    },
                    span,
                ));
            }
        };

        let generic_struct_def = match generic_struct_type.get_kind(&self.type_store) {
            TypeKind::CompositeDefinition(def) => def.clone(),
            _ => {
                return Err(Located::new(
                    SemanticError::NotAGenericType {
                        name: name.to_string(),
                    },
                    span,
                ));
            }
        };

        let def = generic_struct_def.borrow();
        let template = def.template.as_ref().ok_or_else(|| {
            Located::new(
                SemanticError::NotAGenericType {
                    name: name.to_string(),
                },
                span,
            )
        })?;
        let generic_params = template.generic_params.as_ref().unwrap();
        let args = self.resolve_arguments(generic_params, generic_args, span)?;
        let cache_key = (name, args);
        if let Some(id) = self.instantiation_cache.get(&cache_key) {
            return Ok(Type::new(*id, span));
        }

        let (concrete, stmt) = self.build_struct(template, generic_args, cache_key.1, span);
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
        let new_uncompiled_struct = UncompiledCompositeType {
            is_pub: template.is_pub,
            cases: template.cases.clone(),
            name: new_name,
            generic_params: None, // It's a concrete type now
            body: substituted_body,
            conformances,
            conditional: vec![],
        };

        let new_struct_stmt = Stmt {
            kind: StmtKind::Struct(new_uncompiled_struct),
            span,
        };

        self.register_names(&new_struct_stmt);
        let concrete = *self.symbol_table.lookup(&new_name).unwrap();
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
        match kind {
            TypeKind::Named(name) if substitution_map.contains_key(&name) => {
                let concrete = substitution_map[&name].get_kind(&self.type_store).clone();
                Type::new(self.type_store.add(concrete), ty.span)
            }
            TypeKind::Access(base, name) => {
                let base = self.substitute_type(&Type::new(base, ty.span), substitution_map);
                Type::new(
                    self.type_store.add(TypeKind::Access(base.get_id(), name)),
                    ty.span,
                )
            }
            TypeKind::GenericInstance(base, args) => {
                let base = self.substitute_type(&Type::new(base, ty.span), substitution_map);
                let args = args
                    .into_iter()
                    .map(|id| {
                        self.substitute_type(&Type::new(id, ty.span), substitution_map)
                            .get_id()
                    })
                    .collect();
                Type::new(
                    self.type_store
                        .add(TypeKind::GenericInstance(base.get_id(), args)),
                    ty.span,
                )
            }
            TypeKind::Array(inner_ty_id) => {
                let inner_ty = Type::new(inner_ty_id, ty.span);
                let substituted_inner_ty = self.substitute_type(&inner_ty, substitution_map);
                let new_id = self
                    .type_store
                    .add(TypeKind::Array(substituted_inner_ty.get_id()));
                Type::new(new_id, ty.span)
            }
            TypeKind::Callable(params, ret) => {
                let params = params
                    .into_iter()
                    .map(|id| {
                        self.substitute_type(&Type::new(id, ty.span), substitution_map)
                            .get_id()
                    })
                    .collect();
                let ret = self.substitute_type(&Type::new(ret, ty.span), substitution_map);
                Type::new(
                    self.type_store
                        .add(TypeKind::Callable(params, ret.get_id())),
                    ty.span,
                )
            }
            TypeKind::Tuple(inner_ty_ids) => {
                let substituted_inner_tys: Vec<TypeId> = inner_ty_ids
                    .iter()
                    .map(|id| {
                        let inner_ty = Type::new(*id, ty.span);
                        self.substitute_type(&inner_ty, substitution_map).get_id()
                    })
                    .collect();
                let new_id = self.type_store.add(TypeKind::Tuple(substituted_inner_tys));
                Type::new(new_id, ty.span)
            }
            // Resolution mutates the external ID. Each specialization needs its own.
            _ => Type::new(self.type_store.add(kind), ty.span),
        }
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
        let mut new_stmt = stmt.clone();
        new_stmt.kind = match &stmt.kind {
            StmtKind::VarDecl(name, is_mut, ty, expr) => {
                let new_ty = self.substitute_type(ty, substitution_map);
                let new_expr = expr
                    .as_ref()
                    .map(|e| self.substitute_expr(e, substitution_map));
                StmtKind::VarDecl(*name, *is_mut, new_ty, new_expr)
            }
            StmtKind::If { cond, body, r#else } => {
                let new_cond = self.substitute_expr(cond, substitution_map);
                let new_body = self.substitute_stmts(body, substitution_map);
                let new_else = r#else
                    .as_ref()
                    .map(|e| Box::new(self.substitute_stmt(e, substitution_map)));
                StmtKind::If {
                    cond: new_cond,
                    body: new_body,
                    r#else: new_else,
                }
            }
            StmtKind::While(cond, body) => {
                let new_cond = self.substitute_expr(cond, substitution_map);
                let new_body = self.substitute_stmts(body, substitution_map);
                StmtKind::While(new_cond, new_body)
            }
            StmtKind::For {
                init,
                cond,
                inc,
                body,
            } => {
                let new_init = Box::new(self.substitute_stmt(init, substitution_map));
                let new_cond = self.substitute_expr(cond, substitution_map);
                let new_inc = self.substitute_expr(inc, substitution_map);
                let new_body = self.substitute_stmts(body, substitution_map);
                StmtKind::For {
                    init: new_init,
                    cond: new_cond,
                    inc: new_inc,
                    body: new_body,
                }
            }
            StmtKind::Return(expr) => {
                let new_expr = expr
                    .as_ref()
                    .map(|e| self.substitute_expr(e, substitution_map));
                StmtKind::Return(new_expr)
            }
            StmtKind::Type(vis, (name, ty), params) => {
                let map = substitution_map
                    .iter()
                    .filter(|(name, _)| !params.contains(name))
                    .map(|(&name, &ty)| (name, ty))
                    .collect();
                StmtKind::Type(
                    *vis,
                    (*name, self.substitute_type(ty, &map)),
                    params.clone(),
                )
            }
            StmtKind::Expr(expr) => StmtKind::Expr(self.substitute_expr(expr, substitution_map)),
            StmtKind::Fn(f) => {
                let func = f.borrow();
                let mut new_proto = func.prototype.clone();
                new_proto.ty = self.substitute_type(&new_proto.ty, substitution_map);
                for arg in &mut new_proto.args {
                    arg.1 = self.substitute_type(&arg.1, substitution_map);
                }
                let new_body = self.substitute_stmts(&func.body, substitution_map);
                let new_func = Function {
                    prototype: new_proto,
                    body: new_body,
                };
                StmtKind::Fn(Rc::new(RefCell::new(new_func)))
            }
            StmtKind::Else(body) => StmtKind::Else(self.substitute_stmts(body, substitution_map)),
            // Other statements that don't contain types or expressions can be cloned directly
            _ => stmt.kind.clone(),
        };
        new_stmt
    }

    fn substitute_expr(&mut self, expr: &Expr, substitution_map: &HashMap<Symbol, &Type>) -> Expr {
        let mut new_expr = expr.clone();
        new_expr.ty = self.substitute_type(&expr.ty, substitution_map);
        new_expr.kind = match &expr.kind {
            ExprKind::Closure(f) => {
                let template = Stmt::new(StmtKind::Fn(f.clone()), expr.span);
                let StmtKind::Fn(specialized) =
                    self.substitute_stmt(&template, substitution_map).kind
                else {
                    unreachable!()
                };
                ExprKind::Closure(specialized)
            }

            ExprKind::Match(m) => {
                let mut m = m.clone();
                m.subject = Box::new(self.substitute_expr(&m.subject, substitution_map));
                for arm in &mut m.arms {
                    arm.value = self.substitute_expr(&arm.value, substitution_map);
                }
                ExprKind::Match(m)
            }
            ExprKind::Ternary { cond, then, r#else } => ExprKind::Ternary {
                cond: Box::new(self.substitute_expr(cond, substitution_map)),
                then: Box::new(self.substitute_expr(then, substitution_map)),
                r#else: Box::new(self.substitute_expr(r#else, substitution_map)),
            },
            ExprKind::Access(lhs, name) => {
                ExprKind::Access(Box::new(self.substitute_expr(lhs, substitution_map)), *name)
            }
            ExprKind::Index(a, i) => ExprKind::Index(
                Box::new(self.substitute_expr(a, substitution_map)),
                Box::new(self.substitute_expr(i, substitution_map)),
            ),
            ExprKind::Tuple(items) => ExprKind::Tuple(
                items
                    .iter()
                    .map(|e| self.substitute_expr(e, substitution_map))
                    .collect(),
            ),
            ExprKind::Array(items) => ExprKind::Array(
                items
                    .iter()
                    .map(|e| self.substitute_expr(e, substitution_map))
                    .collect(),
            ),
            ExprKind::BinOp(op) => {
                let new_lhs = Box::new(self.substitute_expr(&op.lhs, substitution_map));
                let new_rhs = Box::new(self.substitute_expr(&op.rhs, substitution_map));
                ExprKind::BinOp(BinOpExpr {
                    lhs: new_lhs,
                    op: op.op.clone(),
                    rhs: new_rhs,
                })
            }
            ExprKind::UnaryOp(op) => {
                let new_rhs = Box::new(self.substitute_expr(&op.rhs, substitution_map));
                ExprKind::UnaryOp(UnaryOpExpr {
                    op: op.op.clone(),
                    rhs: new_rhs,
                })
            }
            ExprKind::Call(call_expr) => {
                let new_callee =
                    Box::new(self.substitute_expr(&call_expr.callee, substitution_map));
                let new_args = call_expr
                    .args
                    .iter()
                    .map(|arg| self.substitute_expr(arg, substitution_map))
                    .collect();
                let new_generic_args = call_expr.generic_args.as_ref().map(|args| {
                    args.iter()
                        .map(|arg| self.substitute_type(arg, substitution_map))
                        .collect()
                });
                ExprKind::Call(CallExpr {
                    callee: new_callee,
                    args: new_args,
                    generic_args: new_generic_args,
                })
            }
            ExprKind::StructInstantiation(inst_expr) => {
                let new_fields = inst_expr
                    .fields
                    .iter()
                    .map(|(name, field_expr)| {
                        (*name, self.substitute_expr(field_expr, substitution_map))
                    })
                    .collect();
                let new_generic_args = inst_expr.generic_args.as_ref().map(|args| {
                    args.iter()
                        .map(|arg| self.substitute_type(arg, substitution_map))
                        .collect()
                });
                ExprKind::StructInstantiation(StructInstantiationExpr {
                    name: inst_expr.name,
                    fields: new_fields,
                    generic_args: new_generic_args,
                })
            }
            ExprKind::Coercion { expr, ty } => {
                let new_expr = Box::new(self.substitute_expr(expr, substitution_map));
                let new_ty = self.substitute_type(ty, substitution_map);
                ExprKind::Coercion {
                    expr: new_expr,
                    ty: new_ty,
                }
            }
            // Other expressions
            _ => expr.kind.clone(),
        };
        new_expr
    }

    fn resolve_member_type(
        &mut self,
        owner: &Rc<RefCell<SyntaxCompositeType>>,
        name: Symbol,
        resolving: &mut HashSet<Symbol>,
    ) -> Option<Type> {
        let ty = owner.borrow().types.get(&name).copied()?;
        if self.aliases.contains_key(&ty.get_id()) {
            return Some(self.resolve_alias(ty, &[], ty.span, resolving));
        }
        self.resolve_type(&ty, &Some(owner.clone()), resolving);
        Some(ty)
    }

    fn resolve_type<'a>(
        &mut self,
        ty: &'a Type,
        self_struct_def: &Option<Rc<RefCell<SyntaxCompositeType>>>,
        resolving: &mut HashSet<Symbol>,
    ) -> &'a Type {
        let current_type_kind = self.type_store.get(ty.get_id()).clone(); // Clone the TypeKind to work with it

        match current_type_kind {
            TypeKind::Named(name) => {
                if name.as_str() == "Self" {
                    if let Some(ct) = self_struct_def {
                        let external_id = self
                            .type_store
                            .add(TypeKind::CompositeDefinition(ct.clone()));
                        self.type_store.set(ty.get_id(), external_id);
                        return ty;
                    } else if let Some(owner) = self.symbol_table.lookup(&name) {
                        self.type_store.set(ty.get_id(), owner.get_id());
                        return ty;
                    } else {
                        self.errors.push(Located::new(
                            SemanticError::InvalidTypeDeclaration {
                                message: "Cannot use \"Self\" outside a Struct".to_string(),
                            },
                            ty.span,
                        ));
                        let invalid_id = self.type_store.add(TypeKind::Invalid);
                        self.type_store.set(ty.get_id(), invalid_id);
                        return ty;
                    }
                }

                if let Some(owner) = self_struct_def
                    && let Some(member) = { owner.borrow().types.get(&name).copied() }
                {
                    let member = self.resolve_alias(member, &[], ty.span, resolving);
                    self.type_store.set(ty.get_id(), member.get_id());
                    return ty;
                }

                if resolving.contains(&name) {
                    self.errors.push(Located::new(
                        SemanticError::CyclicTypeDefinition {
                            name: name.to_string(),
                        },
                        ty.span,
                    ));
                    let invalid_id = self.type_store.add(TypeKind::Invalid);
                    self.type_store.set(ty.get_id(), invalid_id);
                    return ty;
                }

                if let Some(resolved_ty) = self.symbol_table.lookup(&name).cloned() {
                    let result = if self.aliases.contains_key(&resolved_ty.get_id()) {
                        self.resolve_alias(resolved_ty, &[], ty.span, resolving)
                    } else {
                        resolving.insert(name);
                        let result = *self.resolve_type(&resolved_ty, self_struct_def, resolving);
                        resolving.remove(&name);
                        result
                    };
                    self.type_store.set(ty.get_id(), result.get_id());
                } else {
                    self.errors.push(Located::new(
                        SemanticError::InvalidType {
                            message: name.to_string(),
                        },
                        ty.span,
                    ));
                    let new_extern_id = self.type_store.add(TypeKind::Invalid);
                    self.type_store.set(ty.get_id(), new_extern_id);
                }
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
            TypeKind::Array(inner_ty_id) => {
                let inner_ty = Type::new(inner_ty_id, ty.span);
                let inner_ty = self.resolve_type(&inner_ty, self_struct_def, resolving);
                let new_extern_id = self.type_store.add(TypeKind::Array(inner_ty.get_id()));
                self.type_store.set(ty.get_id(), new_extern_id);
            }
            TypeKind::Callable(params, ret) => {
                for id in params.into_iter().chain([ret]) {
                    self.resolve_type(&Type::new(id, ty.span), self_struct_def, resolving);
                }
            }
            TypeKind::Tuple(inner_ty_ids) => {
                let mut resolved_inner_types = Vec::new();
                for inner_ty_id in inner_ty_ids {
                    let inner_ty = Type::new(inner_ty_id, ty.span);
                    let resolved_inner_ty =
                        self.resolve_type(&inner_ty, self_struct_def, resolving);
                    resolved_inner_types.push(resolved_inner_ty.get_id());
                }
                let new_extern_id = self.type_store.add(TypeKind::Tuple(resolved_inner_types));
                self.type_store.set(ty.get_id(), new_extern_id);
            }
            TypeKind::Access(obj_id, field) => {
                let nested_type =
                    self.member_binding(obj_id, field, ty.span, self_struct_def, resolving);
                let result = match nested_type {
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
) -> Result<TypeStorage, Vec<Located<SemanticError>>> {
    let mut analyzer = Analyzer::new(file_id, type_store);
    analyzer.analyze(ast)?;
    Ok(analyzer.type_store)
}
