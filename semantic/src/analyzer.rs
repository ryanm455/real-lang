use errors::{FileId, Located, SemanticError, SimpleSpan};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use symbols::interner::Symbol;
use symbols::table::SymbolTable;
use syntax::ast::{BinOpExpr, CallExpr, Expr, ExprKind, Function, Prototype, Stmt, StmtKind, StructInstantiationExpr, UnaryOpExpr, UncompiledCompositeType};
use syntax::ty::{
    BuiltinType, CompositeType as SyntaxCompositeType, ConvertFunctionType, FunctionType,
    LiteralType, ProtocolType, StandardLibraryType, Type, TypeId, TypeKind,
};
use syntax::type_provider::TypeStorage;

/*
* Pass 1 (`register_names`): This pass should only register the names of types and functions in the symbol table. It should not perform any type resolution or use the resolving set.
* Pass 2 (`populate_members`): This pass populates the members of structs. When it encounters a field or method type, it should call self.resolve_type (which in turn calls resolve_type). This is where the
*   resolving set should be used, but it needs to be passed correctly. The recursive call to populate_members for nested structs is still problematic because it's trying to modify self while self is already
*   immutably borrowed by the outer populate_members loop.
* Pass 3 (`analyze_stmt`): This pass performs the full type checking and analysis of expressions. It will call resolve_type and analyze_expr, which will correctly use the resolving set.
*/

pub struct Analyzer {
    symbol_table: SymbolTable<Type>,
    errors: Vec<Located<SemanticError>>,
    file_id: FileId,
    type_store: TypeStorage,
    instantiation_cache: HashMap<(Symbol, Vec<TypeKind>), TypeId>,
    pending_stmts: Vec<Stmt>,
    analysis_depth: usize,
}

impl Analyzer {
    /// Checks if a type `from` can be coerced to a type `to`.
    fn can_coerce(&self, from_kind: &TypeKind, to_kind: &TypeKind) -> bool {
        // A type can always be coerced to itself.
        if from_kind == to_kind {
            return true;
        }

        match (from_kind, to_kind) {
            (
                TypeKind::UnresolvedLiteral(LiteralType::Int),
                TypeKind::CompositeInstance(to_composite),
            ) => to_composite
                .borrow()
                .conformances
                .iter()
                .map(|c| c.borrow().name.as_str())
                .collect::<Vec<&str>>()
                .contains(&"ExpressibleByIntegerLiteral"),
            (
                TypeKind::UnresolvedLiteral(LiteralType::Float),
                TypeKind::CompositeInstance(to_composite),
            ) => to_composite
                .borrow()
                .conformances
                .iter()
                .map(|c| c.borrow().name.as_str())
                .collect::<Vec<&str>>()
                .contains(&"ExpressibleByFloatLiteral"),
            (
                TypeKind::UnresolvedLiteral(LiteralType::Bool),
                TypeKind::CompositeInstance(to_composite),
            ) => to_composite
                .borrow()
                .conformances
                .iter()
                .map(|c| c.borrow().name.as_str())
                .collect::<Vec<&str>>()
                .contains(&"ExpressibleByBooleanLiteral"),

            // // Builtin -> Composite
            // (
            //     TypeKind::Builtin(from_builtin),
            //     TypeKind::CompositeDefinition(to_composite)
            //     | TypeKind::CompositeInstance(to_composite),
            // ) => {
            //     let to_name = to_composite.borrow().name;
            //     match from_builtin {
            //         BuiltinType::Int(64)
            //             if [Symbol::intern("Int"), Symbol::intern("Int64")].contains(&to_name) =>
            //         {
            //             true
            //         }
            //         BuiltinType::Int(32) if to_name == Symbol::intern("Int32") => true,

            //         BuiltinType::Float(_) if to_name == Symbol::intern("Float") => true,
            //         BuiltinType::Bool if to_name == Symbol::intern("Bool") => true,
            //         _ => false,
            //     }
            // }
            _ => false,
        }
    }

    /// Coerces the types of binary operation operands if necessary and returns the resulting type.
    fn coerce_binop(&mut self, lhs: &mut Expr, rhs: &mut Expr, span: SimpleSpan) -> Type {
        if matches!(lhs.ty.get_kind(&self.type_store), TypeKind::UnresolvedLiteral(_))
            && matches!(rhs.ty.get_kind(&self.type_store), TypeKind::UnresolvedLiteral(_))
        {
            self.default_unresolved_in_expr(lhs);
            self.default_unresolved_in_expr(rhs);
        }

        if self.coerce_expr(rhs, &lhs.ty) {
            return lhs.ty.clone();
        }

        if self.coerce_expr(lhs, &rhs.ty) {
            return rhs.ty.clone();
        }

        self.errors.push(Located::new(
            SemanticError::TypeMismatch {
                expected: format!("{}", lhs.ty.get_kind(&self.type_store)),
                found: format!("{}", rhs.ty.get_kind(&self.type_store)),
            },
            span,
        ));
        lhs.ty.clone()
    }

    pub fn new(file_id: FileId, type_store: TypeStorage) -> Self {
        Analyzer {
            symbol_table: SymbolTable::new(),
            errors: Vec::new(),
            file_id,
            type_store,
            instantiation_cache: HashMap::new(),
            pending_stmts: Vec::new(),
            analysis_depth: 0,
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
            .insert(Symbol::intern(name), new_ty.clone());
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
            name: builtin_sy,
            fields: vec![],
            methods: vec![],
            types: HashMap::new(),
            parent: None,
            conformances: vec![],
            template: None,
        }));

        let int64_ty = self.add_builtin_type("Int64", BuiltinType::Int(64), &builtin_ty_rc);
        self.add_builtin_type("Float64", BuiltinType::Float(64), &builtin_ty_rc);
        let bool_ty = self.add_builtin_type("Bool", BuiltinType::Bool, &builtin_ty_rc);
        self.add_builtin_type("RawPointer", BuiltinType::RawPointer, &builtin_ty_rc);
        self.add_builtin_type("Void", BuiltinType::Void, &builtin_ty_rc);

        self.add_builtin_method(
            "int64_add",
            vec![("arg1", int64_ty.clone()), ("arg2", int64_ty.clone())],
            int64_ty,
            &builtin_ty_rc,
        );

        self.add_builtin_method(
            "bool_eq",
            vec![("arg1", bool_ty.clone()), ("arg2", bool_ty.clone())],
            bool_ty.clone(),
            &builtin_ty_rc,
        );

        self.add_builtin_method(
            "bool_neq",
            vec![("arg1", bool_ty.clone()), ("arg2", bool_ty.clone())],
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

    // fn add_standard_library_type(&mut self, name: &str, ty: StandardLibraryType) {
    //     self.symbol_table.add_symbol(
    //         Symbol::intern(name),
    //         Type::new(
    //             self.type_store.add(TypeKind::StandardLibrary(ty)),
    //             SimpleSpan::dummy(self.file_id),
    //         ),
    //     );
    // }

    // fn add_standard_library_types(&mut self) {
    //     // Add StandardLibrary.Int (representing the Int struct)
    //     // Note: The actual struct definition will be parsed from std/int.rl
    //     // This just makes the 'Int' type name resolvable.
    //     self.add_standard_library_type("Int", StandardLibraryType::Int(BuiltinType::Int(64)));
    //     // Add StandardLibrary.Float
    //     self.add_standard_library_type("Float", StandardLibraryType::Float(BuiltinType::Float(64)));
    //     // Add StandardLibrary.String
    //     self.add_standard_library_type("String", StandardLibraryType::String);
    // }

    pub fn analyze(&mut self, ast: &mut Vec<Stmt>) -> Result<(), Vec<Located<SemanticError>>> {
        self.symbol_table.enter_scope();
        self.add_standard_library_builtins();
        // self.add_standard_library_types();

        let mut resolving_set = HashSet::new();
        self.do_analysis(ast, &mut resolving_set)?;

        self.symbol_table.exit_scope();

        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(self.errors.clone())
        }
    }

    fn default_unresolved_literals(
        &mut self,
        ast: &mut [Stmt],
    ) -> Result<(), Vec<Located<SemanticError>>> {
        for stmt in ast {
            match &mut stmt.kind {
                StmtKind::Expr(expr) => self.default_unresolved_in_expr(expr),
                StmtKind::If { cond, body, r#else } => {
                    self.default_unresolved_in_expr(cond);
                }
                StmtKind::Return(Some(expr)) => self.default_unresolved_in_expr(expr),
                StmtKind::While(expr, stmts) => {
                    self.default_unresolved_in_expr(expr);
                }
                StmtKind::For {
                    init,
                    cond,
                    inc,
                    body,
                } => {
                    self.default_unresolved_in_expr(cond);
                    self.default_unresolved_in_expr(inc);
                }
                StmtKind::Break => todo!(),
                StmtKind::Continue => todo!(),
                StmtKind::VarDecl(sym, _, ty, expr) => {
                    if let Some(expr) = expr {
                        self.default_unresolved_in_expr(expr);
                        self.type_store.set(ty.get_id(), expr.ty.get_id());
                    }

                    self.symbol_table.add_symbol(*sym, ty.clone());
                }

                _ => (),
            }
        }
        Ok(())
    }

    fn default_unresolved_in_expr(&mut self, expr: &mut Expr) {
        match &mut expr.kind {
            ExprKind::BinOp(op) => {
                self.default_unresolved_in_expr(&mut op.lhs);
                self.default_unresolved_in_expr(&mut op.rhs);
                self.type_store.set(expr.ty.get_id(), op.lhs.ty.get_id());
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
                        SemanticError::InvalidType { message: name.into() }, expr,
                    );
                }
            }
            ExprKind::Variable(var) => {
                if let Some(ty) = self.symbol_table.lookup(var) {
                    self.type_store.set(expr.ty.get_id(), ty.get_id());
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
        // Pass 1: Register all top-level declarations (names only)
        for stmt in ast.iter() {
            self.register_names(stmt);
        }
        // Templates remain available through the symbol table until instantiated.
        ast.retain(|stmt| !matches!(&stmt.kind, StmtKind::Struct(def) if def.generic_params.is_some()));

        // Pass 2: Populate struct members
        for stmt in ast.iter() {
            self.populate_members(stmt, resolving);
        }

        // Pass 3: Analyze statements and expressions
        for stmt in ast.iter_mut() {
            self.analyze_stmt(stmt, resolving)?;
        }

        if self.analysis_depth == 1 {
            while !self.pending_stmts.is_empty() {
                let mut batch = std::mem::take(&mut self.pending_stmts);
                for stmt in &mut batch {
                    self.analyze_stmt(stmt, resolving)?;
                }
                ast.append(&mut batch);
            }
        }
        self.default_unresolved_literals(ast)?;
        self.analysis_depth -= 1;

        self.symbol_table.exit_scope();

        Ok(())
    }

    fn register_names(&mut self, stmt: &Stmt) {
        match &stmt.kind {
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

    fn populate_members(
        &mut self,
        stmt: &Stmt,
        resolving: &mut HashSet<Symbol>,
    ) {
        match &stmt.kind {
            StmtKind::Struct(uncomp_ty) => {
                let cp = match self.symbol_table.lookup(&uncomp_ty.name).unwrap().get_id() {
                    id => match self.type_store.get(id) {
                        TypeKind::CompositeDefinition(def) => def.clone(),
                        _ => unreachable!(),
                    },
                };

                for stmt in &uncomp_ty.body {
                    match &stmt.kind {
                        StmtKind::VarDecl(field_name, is_mut, field_ty, _) => {
                            self.resolve_type(field_ty, &Some(cp.clone()), resolving);
                            cp.borrow_mut()
                                .fields
                                .push((*field_name, *field_ty, *is_mut));
                        }
                        StmtKind::Fn(f) => {
                            self.resolve_type(
                                &f.borrow().prototype.ty,
                                &Some(cp.clone()),
                                resolving,
                            );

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
                        StmtKind::Type(_is_pub, (type_name, type_def)) => {
                            self.resolve_type(type_def, &Some(cp.clone()), resolving);
                            cp.borrow_mut().types.insert(*type_name, *type_def);
                        }
                        i => unreachable!("{}", i),
                    }
                }

                for conformance in &uncomp_ty.conformances {
                    if let Some(proto_ty) = self.symbol_table.lookup(conformance) {
                        if let TypeKind::Protocol(protocol) =
                            proto_ty.get_kind(&self.type_store).clone()
                        {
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
            _ => (),
        }

    }

    // Resolving Self redirects a type ID. Never redirect the shared
    // protocol declaration to its first conforming type.
    fn requirement_type(&mut self, ty: Type, cp: &Rc<RefCell<SyntaxCompositeType>>, resolving: &mut HashSet<Symbol>) -> Type {
        let kind = ty.get_kind(&self.type_store).clone();
        let local = Type::new(self.type_store.add(kind), ty.span);
        self.resolve_type(&local, &Some(cp.clone()), resolving);
        local
    }

    fn check_conformance(
        &mut self,
        cp: &Rc<RefCell<SyntaxCompositeType>>,
        resolving: &mut HashSet<Symbol>,
        span: SimpleSpan,
    ) -> Result<(), Vec<Located<SemanticError>>> {
        let protocols = cp
            .borrow()
            .conformances
            .iter()
            .map(|p| p.clone())
            .collect::<Vec<_>>();

        for protocol in &protocols {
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

                            if required_param_ty.get_kind(&self.type_store)
                                != provided_param_ty.get_kind(&self.type_store)
                            {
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

                        if required_return.get_kind(&self.type_store)
                            != provided_method.return_type.get_kind(&self.type_store)
                        {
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

    fn convert_definition_to_instance<'t>(&mut self, ty: &'t Type) -> Type {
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

    fn output_tuple_type(&self, ty: &TypeKind) -> String {
        match ty {
            TypeKind::Tuple(items) => format!(
                "({})",
                items
                    .iter()
                    .map(|i| format!("{}", self.output_tuple_type(self.type_store.get(*i))))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            i => format!("{}", i),
        }
    }

    fn coerce_expr(&mut self, expr: &mut Expr, to_ty: &Type) -> bool {
        // micro-optimisations: bind to local variables to avoid repeated lookups
        let to_kind = to_ty.get_kind(&self.type_store).clone();

        // 1) If we're coercing a tuple -> tuple, coerce each element then rebuild the tuple type
        if let (TypeKind::Tuple(target_elem_ids), ExprKind::Tuple(tuple_values)) =
            (&to_kind, &mut expr.kind)
        {
            // Coerce each element to the corresponding target element type (convert definition -> instance).
            // Collect the resulting element type ids after coercion to rebuild the tuple type.
            let mut new_elem_type_ids: Vec<_> = Vec::with_capacity(tuple_values.len());

            for (target_elem_id, val) in target_elem_ids.iter().zip(tuple_values.iter_mut()) {
                // Build the target Type for this element and convert if necessary
                let target_elem_type = Type::new(*target_elem_id, to_ty.span);
                let target_elem_type = self.convert_definition_to_instance(&target_elem_type);

                // Recursively coerce the element expression to that target element type.
                if !self.coerce_expr(val, &target_elem_type) {
                    // If any element fails, abort and return false.
                    return false;
                }

                // After coercion, val.ty should reflect the outer/instance type of the element.
                // Use its TypeId when rebuilding the tuple kind so the tuple's type references the
                // actual (possibly-instanced) element types.
                new_elem_type_ids.push(val.ty.get_id());
            }

            // Rebuild a fresh tuple type whose element entries are the coerced element type ids.
            // This avoids mutating shared type ids and ensures the tuple's type is up-to-date.
            let new_tuple_kind = TypeKind::Tuple(new_elem_type_ids);
            // NOTE: replace `insert` with whatever your type_store API uses (e.g. `intern`, `add`, etc.)
            let new_tuple_id = self.type_store.add(new_tuple_kind);
            expr.ty = Type::new(new_tuple_id, to_ty.span);

            return true;
        }

        // 2) Non-tuple scalar/struct coercions: check can_coerce and wrap in a Coercion expr if needed.
        let expr_kind = expr.ty.get_kind(&self.type_store);
        if self.can_coerce(expr_kind, &to_kind) {
            // If the kinds are already equal, nothing to do.
            if expr_kind != &to_kind {
                // Save original expression (we'll wrap it in a coercion)
                let mut original_expr = expr.clone();

                // Find the inner "value" field type on the composite type (existing logic).
                // We avoid mutating any existing TypeId mappings in the type store.
                let value_field_ty = match to_kind {
                    TypeKind::CompositeDefinition(ref c) | TypeKind::CompositeInstance(ref c) => c
                        .borrow()
                        .fields
                        .iter()
                        .find(|f| f.0 == Symbol::intern("value"))
                        .expect("composite target must have a `value` field")
                        .1
                        .clone(),
                    _ => {
                        // If we can_coerce but the target isn't composite-like, keep original behaviour:
                        // wrap original in coercion and set expr.ty to to_ty.clone()
                        original_expr.ty = original_expr.ty.clone();
                        expr.kind = ExprKind::Coercion {
                            expr: Box::new(original_expr),
                            ty: to_ty.clone(),
                        };
                        expr.ty = to_ty.clone();

                        return true;
                    }
                };

                // Instead of mutating a shared TypeId, set the inner/original expression's type to a fresh
                // Type that corresponds to the `value` field. This keeps the type graph acyclic and local.
                original_expr.ty = value_field_ty;

                // Wrap original in a Coercion node whose outer type is the requested `to_ty`.
                expr.kind = ExprKind::Coercion {
                    expr: Box::new(original_expr),
                    ty: to_ty.clone(),
                };
                expr.ty = to_ty.clone();
            }
            return true;
        }

        false
    }

    fn coerce_expr_error(&mut self, expr: &mut Expr, to_ty: &Type) {
        if !self.coerce_expr(expr, to_ty) {
            self.errors.push(Located::new(
                SemanticError::TypeMismatch {
                    expected: format!("{}", to_ty.get_kind(&self.type_store)),
                    found: format!("{}", expr.ty.get_kind(&self.type_store)),
                },
                expr.span,
            ));
        }
    }

    fn convert_condition<'e>(&mut self, cond: &'e mut Expr) -> &'e mut Expr {
        let target_ty = self
            .symbol_table
            .lookup(&Symbol::intern("Bool"))
            .unwrap()
            .clone();
        let target_ty = self.convert_definition_to_instance(&target_ty);
        self.coerce_expr_error(cond, &target_ty);
        cond
    }

    fn convert_integer_index<'e>(&mut self, idx: &'e mut Expr) -> &'e mut Expr {
        let target_ty = self
            .symbol_table
            .lookup(&Symbol::intern("Int"))
            .unwrap()
            .clone();
        let target_ty = self.convert_definition_to_instance(&target_ty);

        let is_valid_int = match idx.ty.get_kind(&self.type_store) {
            TypeKind::CompositeInstance(inst) => inst
                .borrow()
                .conformances
                .iter()
                .map(|c| c.borrow().name)
                .find(|n| n.as_str() == Symbol::intern("ExpressibleByIntegerLiteral").as_str())
                .is_some(),
            _ => false,
        };

        if !is_valid_int {
            self.coerce_expr_error(idx, &target_ty);
        }

        idx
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
                // Pass 1 for for-loop scope
                self.register_names(init);
                for stmt in body.iter() {
                    self.register_names(stmt);
                }

                // Pass 2 for for-loop scope
                self.populate_members(init, resolving);
                for stmt in body.iter() {
                    self.populate_members(stmt, resolving);
                }

                // Pass 3 for for-loop scope
                self.analyze_stmt(init, resolving)?;
                self.analyze_expr(cond, resolving);
                self.analyze_expr(inc, resolving);
                self.convert_condition(cond);
                for stmt in body.iter_mut() {
                    self.analyze_stmt(stmt, resolving)?;
                }
                self.default_unresolved_literals(body)?;

                self.symbol_table.exit_scope();
            }
            StmtKind::Return(Some(expr)) => {
                self.analyze_expr(expr, resolving);
            }
            StmtKind::VarDecl(name, _is_mut, ty, initializer) => {
                if let Some(expr) = initializer {
                    self.analyze_expr(expr, resolving);
                    if ty.get_kind(&self.type_store) == &TypeKind::Unknown {
                        // Infer the type from the initializer.
                        self.type_store.set(ty.get_id(), expr.ty.get_id());
                    } else {
                        // An explicit type was provided. Check if the initializer can be coerced.
                        self.resolve_type(ty, &None, resolving);
                        let ty = self.convert_definition_to_instance(ty);
                        self.coerce_expr_error(expr, &ty);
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

                self.register_prototype_args(&f.borrow().prototype);
                for stmt in f.borrow().body.iter() {
                    self.register_names(stmt);
                }

                for stmt in f.borrow().body.iter() {
                    self.populate_members(stmt, resolving);
                }

                self.resolve_type(&f.borrow().prototype.ty, &None, resolving);
                self.analyze_prototype_args(&f.borrow().prototype, resolving);
                for stmt in f.borrow_mut().body.iter_mut() {
                    self.analyze_stmt(stmt, resolving)?;
                }
                self.default_unresolved_literals(&mut f.borrow_mut().body)?;

                self.symbol_table.exit_scope();
            }
            StmtKind::Struct(uncomp_composite_ty) => {
                // Nested structs are handled by recursive calls to do_analysis
                for stmt in &mut uncomp_composite_ty.body {
                    self.analyze_stmt(stmt, resolving)?;
                }

                let cp = match self
                    .symbol_table
                    .lookup(&uncomp_composite_ty.name)
                    .unwrap()
                    .get_id()
                {
                    id => match self.type_store.get(id) {
                        TypeKind::CompositeDefinition(def) => def.clone(),
                        i => unreachable!("{}", i),
                    },
                };

                self.check_conformance(&cp, resolving, stmt.span)?;
            }
            StmtKind::Expr(expr) => {
                self.analyze_expr(expr, resolving);
            }
            StmtKind::Prototype(ref_cell) => {
                self.resolve_type(&ref_cell.borrow().ty, &None, resolving);
                self.analyze_prototype_args(&ref_cell.borrow(), resolving);
            }
            StmtKind::Type(_, (name, ty)) => {
                self.resolve_type(ty, &None, resolving);
                // This is a nested type definition, add it to the current scope
                self.symbol_table.add_symbol(*name, *ty);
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

    fn analyze_prototype_args(&mut self, prototype: &Prototype, resolving: &mut HashSet<Symbol>) {
        for (name, ty) in &prototype.args {
            self.resolve_type(ty, &None, resolving);

            let ty = self.convert_definition_to_instance(ty);

            self.symbol_table.add_symbol(*name, ty);
        }
    }

    fn report_error_and_set_invalid(&mut self, error: SemanticError, expr: &Expr) {
        self.errors.push(Located::new(error, expr.span));
        let invalid_id = self.type_store.add(TypeKind::Invalid);
        self.type_store.set(expr.ty.get_id(), invalid_id);
    }

    fn analyze_expr<'a>(
        &mut self,
        expr: &'a mut Expr,
        resolving: &mut HashSet<Symbol>,
    ) -> &'a Type {
        match &mut expr.kind {
            ExprKind::Literal(lit) => {
                let literal_type = lit.literal_type(expr.span, &mut self.type_store);
                self.resolve_type(&literal_type, &None, resolving);

                self.type_store.set(expr.ty.get_id(), literal_type.get_id());
            }
            ExprKind::Variable(name) => {
                if let Some(ty) = self.symbol_table.lookup(name) {
                    let new_ty = ty.clone();
                    let new_ty = match self.type_store.get(ty.get_id()) {
                        TypeKind::Named(_) => self.resolve_type(&new_ty, &None, resolving),
                        _ => &new_ty,
                    };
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
            ExprKind::BinOp(op) => {
                self.analyze_expr(&mut op.lhs, resolving);
                self.analyze_expr(&mut op.rhs, resolving);

                let result_ty = self.coerce_binop(&mut op.lhs, &mut op.rhs, expr.span);
                self.type_store.set(expr.ty.get_id(), result_ty.get_id());
            }
            ExprKind::UnaryOp(op) => {
                self.analyze_expr(&mut op.rhs, resolving);
                // may not be right
                self.type_store.set(expr.ty.get_id(), op.rhs.ty.get_id());
            }
            ExprKind::Call(call_expr) => {
                self.analyze_expr(&mut call_expr.callee, resolving);

                let mut arg_types: Vec<Type> = Vec::new();
                for arg in call_expr.args.iter_mut() {
                    arg_types.push(self.analyze_expr(arg, resolving).clone());
                }

                if let ExprKind::Access(composite_expr, method_name) = &call_expr.callee.kind {
                    let mut composite_expr = composite_expr.clone();
                    let composite_ty = self.analyze_expr(&mut composite_expr, resolving);

                    let (_struct_name, methods) = match self.type_store.get(composite_ty.get_id()) {
                        TypeKind::CompositeInstance(comp_type) => {
                            (comp_type.borrow().name, comp_type.borrow().methods.clone())
                        }
                        TypeKind::StandardLibrary(i) => {
                            self.report_error_and_set_invalid(
                                SemanticError::StructNotFound {
                                    name: i.to_string(),
                                },
                                &mut composite_expr,
                            );
                            return &mut expr.ty;
                        }
                        _ => {
                            self.report_error_and_set_invalid(
                                SemanticError::InvalidOperation {
                                    message: format!(
                                        "cannot call method on type `{}`",
                                        composite_ty.get_kind(&self.type_store)
                                    ),
                                },
                                &mut composite_expr,
                            );
                            return &mut expr.ty;
                        }
                    };

                    if let Some((_, method_func_type)) =
                        methods.iter().find(|(name, _)| name == method_name)
                    {
                        if !method_func_type.is_static {
                            arg_types.insert(0, composite_ty.clone());
                        }

                        if arg_types.len() != method_func_type.params.len() {
                            self.report_error_and_set_invalid(
                                SemanticError::MismatchedArgumentCount {
                                    expected: method_func_type.params.len(),
                                    found: arg_types.len(),
                                },
                                expr,
                            );
                            return &mut expr.ty;
                        }

                        for (i, (_param_name, param_ty)) in
                            method_func_type.params.iter().enumerate()
                        {
                            let target = self.convert_definition_to_instance(param_ty);
                            self.coerce_expr_error(&mut call_expr.args[i], &target);
                        }
                        self.type_store
                            .set(expr.ty.get_id(), method_func_type.return_type.get_id());
                    } else {
                        self.report_error_and_set_invalid(
                            SemanticError::MethodNotFound {
                                struct_name: composite_ty.to_string(),
                                method_name: method_name.to_string(),
                            },
                            expr,
                        );
                    }
                } else if let TypeKind::Function(func_ty) =
                    self.type_store.get(call_expr.callee.ty.get_id()).clone()
                {
                    if arg_types.len() != func_ty.params.len() {
                        self.report_error_and_set_invalid(
                            SemanticError::MismatchedArgumentCount {
                                expected: func_ty.params.len(),
                                found: arg_types.len(),
                            },
                            expr,
                        );
                        return &mut expr.ty;
                    }

                    for (i, (_param_name, param_ty)) in func_ty.params.iter().enumerate() {
                        let target = self.convert_definition_to_instance(param_ty);
                        self.coerce_expr_error(&mut call_expr.args[i], &target);
                    }
                    let result = self.convert_definition_to_instance(&func_ty.return_type);
                    self.type_store.set(expr.ty.get_id(), result.get_id());
                } else {
                    self.report_error_and_set_invalid(
                        SemanticError::InvalidOperation {
                            message: format!(
                                "not a function: `{}`",
                                call_expr.callee.ty.get_kind(&self.type_store)
                            ),
                        },
                        expr,
                    );
                }
            }
            ExprKind::Index(array, index) => {
                let array_ty = self.analyze_expr(array, resolving);
                self.analyze_expr(index, resolving);

                self.convert_integer_index(index);

                if let TypeKind::Array(elem_ty_id) = self.type_store.get(array_ty.get_id()) {
                    self.type_store.set(expr.ty.get_id(), *elem_ty_id);
                } else {
                    self.report_error_and_set_invalid(
                        SemanticError::InvalidArrayIndexing {
                            message: format!(
                                "not an array: `{}`",
                                array_ty.get_kind(&self.type_store)
                            ),
                        },
                        expr,
                    );
                }
            }
            ExprKind::Ternary { cond, then, r#else } => {
                self.analyze_expr(cond, resolving);
                let then_ty = self.analyze_expr(then, resolving);
                let else_ty = self.analyze_expr(r#else, resolving);
                if then_ty.get_kind(&self.type_store) != else_ty.get_kind(&self.type_store) {
                    self.errors.push(Located::new(
                        SemanticError::TypeMismatch {
                            expected: format!("{}", then_ty.get_kind(&self.type_store)),
                            found: format!("{}", else_ty.get_kind(&self.type_store)),
                        },
                        expr.span,
                    ));
                }
                self.type_store.set(expr.ty.get_id(), then_ty.get_id());
            }
            ExprKind::Tuple(exprs) => {
                let mut types = Vec::new();
                for expr in exprs {
                    types.push(self.analyze_expr(expr, resolving).clone());
                }
                let tuple_type = self.type_store.add(TypeKind::Tuple(
                    types.into_iter().map(|t| t.get_id()).collect(),
                ));
                self.type_store.set(expr.ty.get_id(), tuple_type);
            }
            ExprKind::StructInstantiation(inst_expr) => {
                if let Some(generic_args) = &inst_expr.generic_args {
                    match self.instantiate_struct(inst_expr.name, generic_args, expr.span) {
                        Ok(concrete) => {
                            let TypeKind::CompositeDefinition(def) = concrete.get_kind(&self.type_store) else {
                                unreachable!()
                            };
                            inst_expr.name = def.borrow().name;
                            inst_expr.generic_args = None;
                            let fields = def.borrow().fields.clone();
                            let mut seen = HashSet::new();
                            for (name, field) in &mut inst_expr.fields {
                                self.analyze_expr(field, resolving);
                                if !seen.insert(*name) {
                                    self.errors.push(Located::new(
                                        SemanticError::DuplicateStructField { name: name.to_string() }, field.span,
                                    ));
                                } else if let Some((_, ty, _)) = fields.iter().find(|(key, _, _)| key == name) {
                                    let target = self.convert_definition_to_instance(ty);
                                    self.coerce_expr_error(field, &target);
                                } else {
                                    self.errors.push(Located::new(SemanticError::FieldNotFound {
                                        struct_name: inst_expr.name.to_string(),
                                        field_name: name.to_string(),
                                    }, field.span));
                                }
                            }
                            expr.ty = self.convert_definition_to_instance(&concrete);
                        }
                        Err(err) => self.report_error_and_set_invalid(err.value, expr),
                    }
                } else {
                    let resolved_struct_type = {
                        let added = self.type_store.add(TypeKind::Named(inst_expr.name));
                        let added = Type::new(added, expr.span);
                        self.resolve_type(&added, &None, resolving);
                        added
                    };

                    let composite_def = if let TypeKind::CompositeDefinition(s) =
                        self.type_store.get(resolved_struct_type.get_id())
                    {
                        Some(s.clone())
                    } else {
                        None
                    };

                    if let Some(s) = composite_def {
                        for (_, field_expr) in &mut inst_expr.fields {
                            self.analyze_expr(field_expr, resolving);
                        }
                        let new_extern_id = self.type_store.add(TypeKind::CompositeInstance(s));
                        self.type_store.set(expr.ty.get_id(), new_extern_id);
                    } else {
                        self.report_error_and_set_invalid(
                            SemanticError::StructNotFound {
                                name: inst_expr.name.to_string(),
                            },
                            expr,
                        );
                    }
                }
            }
            ExprKind::Access(lhs, field_name) => {
                let lhs_ty = self.analyze_expr(lhs, resolving);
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
                                let fn_ty =
                                    self.type_store.add(TypeKind::Function(method_ty.clone()));
                                self.type_store.set(expr.ty.get_id(), fn_ty);
                            }
                        } else {
                            self.report_error_and_set_invalid(
                                SemanticError::FieldNotFound {
                                    struct_name: composite_type.borrow().name.to_string(),
                                    field_name: field_name.to_string(),
                                },
                                expr,
                            );
                        }
                    }
                    TypeKind::CompositeDefinition(composite_def) => {
                        if let Some(_) = composite_def
                            .borrow()
                            .fields
                            .iter()
                            .find(|f| f.0 == *field_name)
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
                                let fn_ty =
                                    self.type_store.add(TypeKind::Function(method_ty.clone()));
                                self.type_store.set(expr.ty.get_id(), fn_ty);
                            }
                        } else if let Some((_, ty)) = composite_def
                            .borrow()
                            .types
                            .iter()
                            .find(|f| f.0 == field_name)
                        {
                            self.resolve_type(&ty.clone(), &None, resolving);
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
                                        message: "Cannot index a tuple type with a non-integer"
                                            .to_string(),
                                    },
                                    expr,
                                );
                                return &expr.ty;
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
                                return &expr.ty;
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
            _ => {
                let new_extern_id = self.type_store.add(TypeKind::Nil);
                self.type_store.set(expr.ty.get_id(), new_extern_id);
            }
        }

        if let TypeKind::Unknown = expr.ty.get_kind(&self.type_store) {
            self.report_error_and_set_invalid(
                SemanticError::CannotInferType { name: expr.to_string() }, expr,
            );
        }

        &expr.ty
    }

    fn instantiate_struct(
        &mut self,
        name: Symbol,
        generic_args: &[Type],
        span: SimpleSpan,
    ) -> Result<Type, Located<SemanticError>> {
        // Look up the generic struct definition
        let generic_struct_type = match self.symbol_table.lookup(&name) {
            Some(ty) => ty.clone(),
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
        let template = def.template.as_ref().ok_or_else(|| Located::new(
            SemanticError::NotAGenericType { name: name.to_string() }, span,
        ))?;
        let generic_params = template.generic_params.as_ref().unwrap();
        let args: Vec<_> = generic_args.iter().map(|arg| {
            self.resolve_type(arg, &None, &mut HashSet::new());
            arg.get_kind(&self.type_store).clone()
        }).collect();
        let cache_key = (name, args);
        if let Some(id) = self.instantiation_cache.get(&cache_key) {
            return Ok(Type::new(*id, span));
        }

        if generic_params.len() != generic_args.len() {
            return Err(Located::new(
                SemanticError::MismatchedArgumentCount {
                    expected: generic_params.len(),
                    found: generic_args.len(),
                },
                span,
            ));
        }

        let substitution_map: HashMap<Symbol, &Type> = generic_params
            .iter()
            .map(|(name, _)| *name)
            .zip(generic_args.iter())
            .collect();

        let substituted_body =
            self.substitute_stmts(&template.body, &substitution_map);

        let new_name_str = format!(
            "{}_{}",
            name,
            generic_args
                .iter()
                .map(|t| t.get_kind(&self.type_store).to_string())
                .collect::<Vec<_>>()
                .join("_")
        );
        let new_name = Symbol::intern(&new_name_str);

        let new_uncompiled_struct = UncompiledCompositeType {
            name: new_name,
            generic_params: None, // It's a concrete type now
            body: substituted_body,
            conformances: template.conformances.clone(),
        };

        let new_struct_stmt = Stmt {
            kind: StmtKind::Struct(new_uncompiled_struct),
            span,
        };

        self.register_names(&new_struct_stmt);
        let concrete = *self.symbol_table.lookup(&new_name).unwrap();
        self.instantiation_cache.insert(cache_key, concrete.get_id());
        self.populate_members(&new_struct_stmt, &mut HashSet::new());
        self.pending_stmts.push(new_struct_stmt);
        Ok(concrete)
    }

    fn substitute_type(&mut self, ty: &Type, substitution_map: &HashMap<Symbol, &Type>) -> Type {
        let kind = ty.get_kind(&self.type_store).clone();
        match kind {
            TypeKind::Generic(name) | TypeKind::Named(name) if substitution_map.contains_key(&name) => {
                let concrete = substitution_map[&name].get_kind(&self.type_store).clone();
                Type::new(self.type_store.add(concrete), ty.span)
            }
            TypeKind::GenericInstance(base, args) => {
                let args = args.into_iter().map(|id| {
                    self.substitute_type(&Type::new(id, ty.span), substitution_map).get_id()
                }).collect();
                Type::new(self.type_store.add(TypeKind::GenericInstance(base, args)), ty.span)
            }
            TypeKind::Array(inner_ty_id) => {
                let inner_ty = Type::new(inner_ty_id, ty.span);
                let substituted_inner_ty = self.substitute_type(&inner_ty, substitution_map);
                let new_id = self
                    .type_store
                    .add(TypeKind::Array(substituted_inner_ty.get_id()));
                Type::new(new_id, ty.span)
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
            StmtKind::Type(vis, (name, ty)) =>
                StmtKind::Type(*vis, (*name, self.substitute_type(ty, substitution_map))),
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
            // Other statements that don't contain types or expressions can be cloned directly
            _ => stmt.kind.clone(),
        };
        new_stmt
    }

    fn substitute_expr(&mut self, expr: &Expr, substitution_map: &HashMap<Symbol, &Type>) -> Expr {
        let mut new_expr = expr.clone();
        new_expr.ty = self.substitute_type(&expr.ty, substitution_map);
        new_expr.kind = match &expr.kind {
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
                    resolving.insert(name);

                    let result = self.resolve_type(&resolved_ty, self_struct_def, resolving);
                    resolving.remove(&name);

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
                // It's a bit awkward to get the name here, maybe there's a better way?
                let name = if let TypeKind::Named(name) = base_type.get_kind(&self.type_store) {
                    *name
                } else {
                    // This should probably be an error
                    panic!("Base of generic instance is not a named type");
                };
                match self.instantiate_struct(name, &arg_types, ty.span) {
                    Ok(concrete) => self.type_store.set(ty.get_id(), concrete.get_id()),
                    Err(err) => self.errors.push(err),
                }
            }
            TypeKind::Array(inner_ty_id) => {
                let inner_ty = Type::new(inner_ty_id, ty.span);
                let inner_ty = self.resolve_type(&inner_ty, self_struct_def, resolving);
                let new_extern_id = self.type_store.add(TypeKind::Array(inner_ty.get_id()));
                self.type_store.set(ty.get_id(), new_extern_id);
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
                let resolved_obj_type = Type::new(obj_id, ty.span);
                let resolved_obj_type =
                    self.resolve_type(&resolved_obj_type, self_struct_def, resolving);
                match self.type_store.get(resolved_obj_type.get_id()).clone() {
                    TypeKind::CompositeDefinition(composite_type_rc) => {
                        if let Some(nested_type) = composite_type_rc.borrow().types.get(&field) {
                            self.resolve_type(nested_type, self_struct_def, resolving);
                            self.type_store.set(ty.get_id(), nested_type.get_id());
                        } else {
                            self.errors.push(Located::new(
                                SemanticError::TypeNotFound {
                                    name: field.to_string(),
                                },
                                ty.span,
                            ));
                            let invalid_id = self.type_store.add(TypeKind::Invalid);
                            self.type_store.set(ty.get_id(), invalid_id);
                        }
                    }
                    TypeKind::CompositeInstance(composite_type_rc) => {
                        if let Some(nested_type) = composite_type_rc.borrow().types.get(&field) {
                            self.resolve_type(nested_type, self_struct_def, resolving);
                            self.type_store.set(ty.get_id(), nested_type.get_id());
                        } else {
                            self.errors.push(Located::new(
                                SemanticError::TypeNotFound {
                                    name: field.to_string(),
                                },
                                ty.span,
                            ));
                            let invalid_id = self.type_store.add(TypeKind::Invalid);
                            self.type_store.set(ty.get_id(), invalid_id);
                        }
                    }
                    i => {
                        self.errors.push(Located::new(
                            SemanticError::InvalidAccessExpression {
                                message: format!("cannot access type member on `{}`", i),
                            },
                            ty.span,
                        ));
                        let invalid_id = self.type_store.add(TypeKind::Invalid);
                        self.type_store.set(ty.get_id(), invalid_id);
                    }
                }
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
