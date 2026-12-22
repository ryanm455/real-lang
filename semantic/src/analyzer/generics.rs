use super::*;
use syntax::type_provider::ValueSemantics;

fn definitely_returns(stmt: &Stmt) -> bool {
    match &stmt.kind {
        StmtKind::Return(_) => true,
        StmtKind::If {
            body,
            r#else: Some(other),
            ..
        } => body.iter().any(definitely_returns) && definitely_returns(other),
        StmtKind::Else(body) => body.iter().any(definitely_returns),
        _ => false,
    }
}

impl Analyzer {
    // Use an isolated type store: resolving a signature redirects occurrence IDs,
    // and calls in a template may request specializations that must never be emitted.
    pub(super) fn check_generic_declarations(
        &self,
        ast: &[Stmt],
    ) -> Result<(), Vec<Located<SemanticError>>> {
        let mut checker = Analyzer::new(self.file_id, self.type_store.clone());
        checker.symbol_table = self.symbol_table.clone();
        checker.aliases = self.aliases.clone();
        checker.function_templates = self.function_templates.clone();
        checker.instantiation_cache = self.instantiation_cache.clone();
        // Nested blocks belong to the declaration, not an outer emission pass.
        checker.analysis_depth = 1;

        let mut templates: Vec<_> = self
            .function_templates
            .values()
            .chain(&self.struct_templates)
            .collect();
        templates.sort_by_key(|stmt| stmt.span.start);
        let mut declarations = Vec::new();
        let mut abstract_types = Vec::new();
        for (index, template) in templates.into_iter().enumerate() {
            let (name, params) = match &template.kind {
                StmtKind::Struct(def) => (def.name, def.generic_params.clone()),
                StmtKind::Fn(f) => {
                    let proto = &f.borrow().prototype;
                    (proto.name, proto.generic_params.clone())
                }
                _ => unreachable!(),
            };
            // Conditional witnesses are checked in their own strengthened environment.
            let name = if matches!(&template.kind, StmtKind::Struct(def) if !def.conditional.is_empty())
            {
                Symbol::intern(&format!("{name}#{index}"))
            } else {
                name
            };
            let params = params.unwrap();
            let mut resolving = HashSet::new();
            let args: Vec<_> = params
                .iter()
                .map(|(param, bound)| {
                    checker.abstract_parameter(name, *param, bound, &mut resolving)
                })
                .collect();
            let mut declaration = match &template.kind {
                StmtKind::Struct(def) => {
                    let keys = checker
                        .resolve_arguments(&params, &args, template.span)
                        .map_err(|e| vec![e])?;
                    checker.build_struct(def, &args, keys, template.span).1
                }
                _ => {
                    let substitutions = params.iter().map(|(name, _)| *name).zip(&args).collect();
                    checker.substitute_stmt(template, &substitutions)
                }
            };
            checker.analyze_stmt(&mut declaration, &mut resolving)?;
            abstract_types.extend(args);
            match &declaration.kind {
                StmtKind::Struct(def) => {
                    for member in &def.body {
                        checker.check_return_paths(member);
                    }
                }
                _ => checker.check_return_paths(&declaration),
            }
            declarations.push(declaration);
        }
        if !checker.errors.is_empty() {
            return Err(checker.errors);
        }

        // Check moves and borrows on the isolated declarations, using exactly
        // the same lowering as concrete calls. Referenced layouts are needed
        // for constructors, but their method bodies must stay untouched.
        let mut lower = crate::desugar::Desugarer::new(self.file_id, checker.type_store);
        lower.register_structs(
            ast.iter().chain(
                self.pending_stmts
                    .iter()
                    .chain(&checker.pending_stmts)
                    .map(|(stmt, _)| stmt),
            ),
        );
        lower.desugar(&mut declarations).map_err(|e| vec![e])?;
        let mut store = lower.into_store();
        let result = crate::ownership::lower(&mut declarations, &mut store);
        // Break the temporary method -> receiver reference cycles.
        for ty in abstract_types {
            if let TypeKind::CompositeDefinition(def) = ty.get_kind(&store) {
                def.borrow_mut().methods.clear();
            }
        }
        result.map_err(|e| vec![e])
    }

    fn check_return_paths(&mut self, stmt: &Stmt) {
        let StmtKind::Fn(f) = &stmt.kind else { return };
        let f = f.borrow();
        if !matches!(f.prototype.ty.get_kind(&self.type_store), TypeKind::Nil)
            && !f.body.iter().any(definitely_returns)
        {
            self.errors.push(Located::new(
                SemanticError::InvalidOperation {
                    message: "Missing return on a reachable path".into(),
                },
                stmt.span,
            ));
        }
    }

    fn opaque_type(
        &mut self,
        name: Symbol,
        span: SimpleSpan,
    ) -> (Type, Rc<RefCell<SyntaxCompositeType>>) {
        self.type_store
            .abstract_parameters
            .insert(name, ValueSemantics::MoveOnly);
        let def = Rc::new(RefCell::new(SyntaxCompositeType {
            cases: vec![],
            name,
            fields: Vec::new(),
            methods: Vec::new(),
            types: HashMap::new(),
            parent: None,
            conformances: Vec::new(),
            template: None,
        }));
        let ty = Type::new(
            self.type_store
                .add(TypeKind::CompositeDefinition(def.clone())),
            span,
        );
        (ty, def)
    }

    // A parameter has a unique nominal identity, no fields, and exactly the
    // requirements of its bound. Resolve Self separately for every parameter.
    fn abstract_parameter(
        &mut self,
        function: Symbol,
        parameter: Symbol,
        bounds: &GenericBounds,
        resolving: &mut HashSet<Symbol>,
    ) -> Type {
        let name = Symbol::intern(&format!("{function}.{parameter}"));
        let (ty, def) = self.opaque_type(name, bounds.span);
        self.install_bounds(name, &def, bounds, resolving);
        ty
    }

    fn install_bounds(
        &mut self,
        name: Symbol,
        def: &Rc<RefCell<SyntaxCompositeType>>,
        bounds: &GenericBounds,
        resolving: &mut HashSet<Symbol>,
    ) {
        for bound in &bounds.protocols {
            let TypeKind::Protocol(protocol) = bound.get_kind(&self.type_store).clone() else {
                continue;
            };
            if protocol.borrow().name.as_str() == "Copyable" {
                // No code is emitted here. The concrete specialization determines
                // which buffers, if any, must be retained for each copy.
                self.type_store
                    .abstract_parameters
                    .insert(name, ValueSemantics::Trivial);
                continue;
            }
            def.borrow_mut().conformances.push(protocol.clone());
            for &associated in &protocol.borrow().associated_types {
                let qualified = Symbol::intern(&format!("{name}.{associated}"));
                let (member, member_def) = self.opaque_type(qualified, bound.span);
                if let Some((_, constraints)) =
                    bounds.associated.iter().find(|(n, _)| *n == associated)
                {
                    self.install_bounds(qualified, &member_def, constraints, resolving);
                }
                def.borrow_mut().types.insert(associated, member);
            }
            for requirement in &protocol.borrow().methods {
                let mut method = (**requirement).clone();
                // A collection may lend an element instead of returning an owned value.
                if protocol.borrow().name.as_str() == "Collection" && method.name.as_str() == "[]" {
                    method.borrows_result = true;
                }
                for (_, arg) in &mut method.params {
                    *arg = self.requirement_type(*arg, def, resolving);
                }
                method.return_type = self.requirement_type(method.return_type, def, resolving);
                method.is_pub = true;
                method.parent = Some(def.clone());
                def.borrow_mut()
                    .methods
                    .push((method.name, Rc::new(method)));
            }
        }
    }

    pub(super) fn satisfies(&self, arg: Type, bound: Type) -> bool {
        let TypeKind::Protocol(protocol) = bound.get_kind(&self.type_store) else {
            return false;
        };
        if protocol.borrow().name.as_str() == "Copyable" {
            return self.type_store.is_copyable(arg);
        }
        match arg.get_kind(&self.type_store) {
            TypeKind::CompositeDefinition(def) | TypeKind::CompositeInstance(def) => def
                .borrow()
                .conformances
                .iter()
                .any(|p| Rc::ptr_eq(p, protocol)),
            _ => false,
        }
    }

    pub(super) fn specialized_name(&self, name: Symbol, generic_args: &[Type]) -> Symbol {
        let arguments = generic_args
            .iter()
            .map(|t| self.type_store.describe(t.get_kind(&self.type_store)))
            .collect::<Vec<_>>()
            .join(", ");
        Symbol::intern(&format!("{name}<{arguments}>"))
    }

    pub(super) fn check_copy_bound(
        &self,
        parameter: Symbol,
        arg: Type,
        span: SimpleSpan,
    ) -> Result<(), Located<SemanticError>> {
        if self.type_store.is_copyable(arg) {
            return Ok(());
        }
        Err(Located::new(
            SemanticError::ProtocolConstraint {
                actual: self.type_store.describe(arg.get_kind(&self.type_store)),
                protocol: "Copyable".into(),
                parameter: parameter.to_string(),
            },
            span,
        ))
    }

    pub(super) fn resolve_arguments(
        &mut self,
        generic_params: &[GenericParameter],
        generic_args: &[Type],
        span: SimpleSpan,
    ) -> Result<Vec<ResolvedType>, Located<SemanticError>> {
        if generic_params.len() != generic_args.len() {
            return Err(Located::new(
                SemanticError::MismatchedArgumentCount {
                    expected: generic_params.len(),
                    found: generic_args.len(),
                },
                span,
            ));
        }

        let mut args = Vec::with_capacity(generic_args.len());
        for ((parameter, bounds), arg) in generic_params.iter().zip(generic_args) {
            self.resolve_type(arg, &None, &mut HashSet::new());
            let kind = arg.get_kind(&self.type_store);
            let resolved = self.type_store.resolved(kind).ok_or_else(|| {
                Located::new(
                    SemanticError::InvalidType {
                        message: self.type_store.describe(kind),
                    },
                    arg.span,
                )
            })?;
            self.check_bounds(*parameter, *arg, bounds, span)?;
            args.push(resolved);
        }
        Ok(args)
    }

    fn check_bounds(
        &mut self,
        parameter: Symbol,
        arg: Type,
        bounds: &GenericBounds,
        span: SimpleSpan,
    ) -> Result<(), Located<SemanticError>> {
        for &bound in &bounds.protocols {
            let TypeKind::Protocol(protocol) = bound.get_kind(&self.type_store) else {
                continue;
            };
            let name = protocol.borrow().name;
            if name.as_str() == "Copyable"
                && let Some(checks) = &mut self.deferred_copy_checks
            {
                checks.push((parameter, arg, span));
                continue;
            }
            if !self.satisfies(arg, bound) {
                return Err(Located::new(
                    SemanticError::ProtocolConstraint {
                        actual: self.type_store.describe(arg.get_kind(&self.type_store)),
                        protocol: name.to_string(),
                        parameter: parameter.to_string(),
                    },
                    span,
                ));
            }
        }
        for (member, constraints) in &bounds.associated {
            let qualified = Symbol::intern(&format!("{parameter}.{member}"));
            let ty = match arg.get_kind(&self.type_store).clone() {
                TypeKind::CompositeDefinition(d) | TypeKind::CompositeInstance(d) => {
                    self.resolve_member_type(&d, *member, &mut HashSet::new())
                }
                _ => None,
            }
            .ok_or_else(|| {
                Located::new(
                    SemanticError::TypeNotFound {
                        name: qualified.to_string(),
                    },
                    span,
                )
            })?;
            self.check_bounds(qualified, ty, constraints, span)?;
        }
        Ok(())
    }

    pub(super) fn register_template(&mut self, stmt: &Stmt) -> bool {
        let params = match &stmt.kind {
            StmtKind::Struct(def) => {
                if def.generic_params.is_some() {
                    self.struct_templates.push(stmt.clone());
                }
                let mut protocols: HashSet<_> = def.conformances.iter().copied().collect();
                for implementation in &def.conditional {
                    // Ownership of a generic value must stay consistent when
                    // substituting a more constrained argument.
                    if implementation.protocol.as_str() == "Drop" {
                        self.errors.push(Located::new(
                            SemanticError::InvalidTypeDeclaration {
                                message: "Drop must be unconditional".into(),
                            },
                            implementation.bounds.span,
                        ));
                        continue;
                    }
                    for method in &implementation.methods {
                        if let StmtKind::Fn(f) = &method.kind
                            && f.borrow().prototype.generic_params.is_some()
                        {
                            self.errors.push(Located::new(
                                SemanticError::InvalidPrototype {
                                    message: "Conditional methods cannot introduce type parameters"
                                        .into(),
                                },
                                method.span,
                            ));
                        }
                    }
                    let mut variant = def.clone();
                    let Some((_, bounds)) = variant
                        .generic_params
                        .iter_mut()
                        .flatten()
                        .find(|(name, _)| *name == implementation.parameter)
                    else {
                        self.errors.push(Located::new(
                            SemanticError::InvalidTypeDeclaration {
                                message: format!(
                                    "Unknown condition parameter {}",
                                    implementation.parameter
                                ),
                            },
                            implementation.bounds.span,
                        ));
                        continue;
                    };
                    if !protocols.insert(implementation.protocol) {
                        self.errors.push(Located::new(
                            SemanticError::InvalidTypeDeclaration {
                                message: format!(
                                    "Duplicate conformance to {}",
                                    implementation.protocol
                                ),
                            },
                            implementation.bounds.span,
                        ));
                        continue;
                    }
                    bounds
                        .protocols
                        .extend_from_slice(&implementation.bounds.protocols);
                    self.validate_bounds(implementation.parameter, bounds);
                    self.struct_templates.push(Stmt::new(
                        StmtKind::Struct(variant),
                        implementation.bounds.span,
                    ));
                }
                def.generic_params.clone()
            }
            StmtKind::Fn(f) => {
                let f = f.borrow();
                if f.prototype.generic_params.is_some() {
                    let id = self
                        .symbol_table
                        .lookup(&f.prototype.name)
                        .unwrap()
                        .get_id();
                    self.function_templates.insert(id, stmt.clone());
                }
                f.prototype.generic_params.clone()
            }
            _ => None,
        };
        let Some(params) = params else { return false };
        if params.is_empty() {
            self.errors.push(Located::new(
                SemanticError::InvalidTypeDeclaration {
                    message: "Expected a type parameter".into(),
                },
                stmt.span,
            ));
        }
        let mut seen = HashSet::new();
        for (param, bounds) in params {
            if !seen.insert(param) {
                self.errors.push(Located::new(
                    SemanticError::InvalidTypeDeclaration {
                        message: format!("Duplicate type parameter {param}"),
                    },
                    bounds.span,
                ));
            }
            self.validate_bounds(param, &bounds);
        }
        true
    }

    fn validate_bounds(&mut self, param: Symbol, bounds: &GenericBounds) {
        let mut names = HashSet::new();
        let mut requirements = HashSet::new();
        for bound in &bounds.protocols {
            if let TypeKind::Named(name) = bound.get_kind(&self.type_store) {
                let Some(ty) = self.symbol_table.lookup(name) else {
                    self.errors.push(Located::new(
                        SemanticError::ProtocolNotFound {
                            name: name.to_string(),
                        },
                        bound.span,
                    ));
                    continue;
                };
                if !matches!(ty.get_kind(&self.type_store), TypeKind::Protocol(_)) {
                    self.errors.push(Located::new(
                        SemanticError::NotAProtocol {
                            name: name.to_string(),
                        },
                        bound.span,
                    ));
                    continue;
                }
                self.type_store.set(bound.get_id(), ty.get_id());
            }
            let TypeKind::Protocol(protocol) = bound.get_kind(&self.type_store) else {
                self.errors.push(Located::new(
                    SemanticError::NotAProtocol {
                        name: self.type_store.describe(bound.get_kind(&self.type_store)),
                    },
                    bound.span,
                ));
                continue;
            };
            let name = protocol.borrow().name;
            if !names.insert(name) {
                self.errors.push(Located::new(
                    SemanticError::InvalidTypeDeclaration {
                        message: format!("Duplicate bound {name} on {param}"),
                    },
                    bound.span,
                ));
                continue;
            }
            let protocol = protocol.borrow();
            for member in protocol
                .associated_types
                .iter()
                .copied()
                .chain(protocol.methods.iter().map(|f| f.name))
            {
                if !requirements.insert(member) {
                    self.errors.push(Located::new(
                        SemanticError::InvalidTypeDeclaration {
                            message: format!("Ambiguous requirement {member} in bounds on {param}"),
                        },
                        bound.span,
                    ));
                }
            }
        }
        let mut seen = HashSet::new();
        for (member, constraints) in &bounds.associated {
            if !seen.insert(*member) || !bounds.protocols.iter().any(|bound| matches!(bound.get_kind(&self.type_store), TypeKind::Protocol(p) if p.borrow().associated_types.contains(member))) {
                self.errors.push(Located::new(SemanticError::InvalidTypeDeclaration {message:format!("Unknown or repeated associated type {param}.{member}")},constraints.span));
            }
            self.validate_bounds(*member, constraints);
        }
    }

    fn infer_from(&mut self, pattern: Type, actual: Type, inferred: &mut HashMap<Symbol, Type>) {
        self.infer_pattern(pattern, actual, inferred, &mut HashSet::new());
    }

    fn infer_pattern(
        &mut self,
        pattern: Type,
        actual: Type,
        inferred: &mut HashMap<Symbol, Type>,
        aliases: &mut HashSet<TypeId>,
    ) {
        match pattern.get_kind(&self.type_store).clone() {
            TypeKind::Named(name) => {
                inferred.entry(name).or_insert(actual);
            }
            TypeKind::GenericInstance(base, parameters) => {
                let TypeKind::Named(name) = *self.type_store.get(base) else {
                    return;
                };
                let patterns: Vec<_> = parameters
                    .into_iter()
                    .map(|id| Type::new(id, pattern.span))
                    .collect();
                if let Some((id, target, scope)) = self.alias_pattern(name, &patterns) {
                    if aliases.insert(id) {
                        let caller = scope.map(|scope| {
                            std::mem::replace(&mut self.symbol_table, (*scope).clone())
                        });
                        self.infer_pattern(target, actual, inferred, aliases);
                        if let Some(caller) = caller {
                            self.symbol_table = caller;
                        }
                        aliases.remove(&id);
                    }
                    return;
                }
                let concrete = match actual.get_kind(&self.type_store) {
                    TypeKind::CompositeInstance(def) | TypeKind::CompositeDefinition(def) => {
                        def.borrow().name
                    }
                    _ => return,
                };
                if let Some((origin, args)) =
                    self.type_store.specializations.get(&concrete).cloned()
                    && origin == name
                {
                    for (pattern, arg) in patterns.into_iter().zip(args) {
                        self.infer_pattern(pattern, arg, inferred, aliases);
                    }
                }
            }
            TypeKind::Tuple(items) => {
                if let TypeKind::Tuple(types) = actual.get_kind(&self.type_store).clone() {
                    for (item, ty) in items.into_iter().zip(types) {
                        self.infer_pattern(
                            Type::new(item, pattern.span),
                            Type::new(ty, actual.span),
                            inferred,
                            aliases,
                        );
                    }
                }
            }
            TypeKind::Callable(params, ret) => {
                if let TypeKind::Callable(actual_params, actual_ret) =
                    actual.get_kind(&self.type_store).clone()
                    && params.len() == actual_params.len()
                {
                    for (lhs, rhs) in params
                        .into_iter()
                        .zip(actual_params)
                        .chain([(ret, actual_ret)])
                    {
                        self.infer_pattern(
                            Type::new(lhs, pattern.span),
                            Type::new(rhs, actual.span),
                            inferred,
                            aliases,
                        );
                    }
                }
            }
            _ => (),
        }
    }

    // Represent an instance method with its own parameters as a function
    // template. Its first argument fixes the enclosing struct parameters.
    pub(super) fn extract_generic_methods(&mut self, ast: &mut Vec<Stmt>) {
        let mut methods = Vec::new();
        for stmt in ast.iter_mut() {
            let StmtKind::Struct(def) = &mut stmt.kind else {
                continue;
            };
            let mut aliases = HashMap::new();
            for member in &def.body {
                if let StmtKind::Type(_, (name, _), _) = &member.kind {
                    aliases.insert(*name, member.span);
                }
            }
            for member in std::mem::take(&mut def.body) {
                if matches!(&member.kind, StmtKind::Fn(f) if f.borrow().prototype.generic_params.is_some())
                {
                    match self.method_template(def, &member, &aliases) {
                        Ok(method) => methods.push(method),
                        Err(error) => self.errors.push(error),
                    }
                } else {
                    def.body.push(member);
                }
            }
        }
        ast.extend(methods);
    }

    fn method_template(
        &mut self,
        def: &UncompiledCompositeType,
        member: &Stmt,
        aliases: &HashMap<Symbol, SimpleSpan>,
    ) -> Result<Stmt, Located<SemanticError>> {
        let StmtKind::Fn(f) = &member.kind else {
            unreachable!()
        };
        let proto = &f.borrow().prototype;
        let outer = def.generic_params.as_deref().unwrap_or_default();
        let inner = proto.generic_params.as_ref().unwrap();
        if proto.is_static || !matches!(proto.args.first(), Some((name,_)) if name.as_str()=="self")
        {
            return Err(Located::new(
                SemanticError::InvalidTypeDeclaration {
                    message: "A generic instance method requires a self parameter".into(),
                },
                member.span,
            ));
        }
        let receiver_ty = proto.args[0].1;
        let valid = match receiver_ty.get_kind(&self.type_store) {
            TypeKind::Named(name) => name.as_str() == "Self" || (outer.is_empty() && *name == def.name),
            TypeKind::GenericInstance(base, args) => {
                matches!(self.type_store.get(*base), TypeKind::Named(n) if *n == def.name)
                    && args.len() == outer.len()
                    && args.iter().zip(outer).all(|(id,(param,_))|
                        matches!(self.type_store.get(*id), TypeKind::Named(name) if name == param))
            }
            _ => false,
        };
        if !valid {
            return Err(Located::new(
                SemanticError::InvalidTypeDeclaration {
                    message: "Receiver type must match the enclosing struct".into(),
                },
                receiver_ty.span,
            ));
        }
        let base = self.type_store.add(TypeKind::Named(def.name));
        let receiver = if outer.is_empty() {
            base
        } else {
            let args = outer
                .iter()
                .map(|(name, _)| self.type_store.add(TypeKind::Named(*name)))
                .collect();
            self.type_store.add(TypeKind::GenericInstance(base, args))
        };
        let receiver = Type::new(receiver, member.span);
        // Qualify aliases with the receiver instead of substituting their
        // targets here: targets may refer to other aliases or to Self.
        let aliases = aliases
            .iter()
            .filter(|(name, _)| !outer.iter().chain(inner).any(|(param, _)| param == *name))
            .map(|(&name, &span)| {
                let id = self
                    .type_store
                    .add(TypeKind::Access(receiver.get_id(), name));
                (name, Type::new(id, span))
            })
            .collect::<Vec<_>>();
        let mut substitutions: HashMap<_, _> =
            aliases.iter().map(|(name, ty)| (*name, ty)).collect();
        substitutions.insert(Symbol::intern("Self"), &receiver);
        let method = self.substitute_stmt(member, &substitutions);
        let StmtKind::Fn(f) = &method.kind else {
            unreachable!()
        };
        {
            let mut f = f.borrow_mut();
            f.prototype.name = Symbol::intern(&format!("{}.{}", def.name, proto.name));
            f.prototype.generic_params = Some(outer.iter().chain(inner).cloned().collect());
        }
        Ok(method)
    }

    fn generic_method(&self, receiver: Type, member: Symbol) -> Option<(Symbol, Vec<Type>)> {
        let TypeKind::CompositeInstance(def) = receiver.get_kind(&self.type_store) else {
            return None;
        };
        let name = def.borrow().name;
        let (owner, args) = self
            .type_store
            .specializations
            .get(&name)
            .cloned()
            .unwrap_or((name, Vec::new()));
        let qualified = Symbol::intern(&format!("{owner}.{member}"));
        self.symbol_table.lookup(&qualified)?;
        Some((qualified, args))
    }

    fn call_template(&self, call: &CallExpr) -> Option<(TypeId, Stmt)> {
        let ExprKind::Variable(name) = call.callee.kind else {
            return None;
        };
        let id = self.symbol_table.lookup(&name)?.get_id();
        Some((id, self.function_templates.get(&id)?.clone()))
    }

    pub(super) fn provide_call_context(&mut self, call: &mut CallExpr, target: Type) {
        if call.generic_args.is_some() {
            return;
        }
        let Some((_, template)) = self.call_template(call) else {
            return;
        };
        let StmtKind::Fn(f) = template.kind else {
            unreachable!()
        };
        let proto = &f.borrow().prototype;
        let mut inferred = HashMap::new();
        self.infer_from(proto.ty, target, &mut inferred);
        call.generic_args = proto
            .generic_params
            .as_ref()
            .unwrap()
            .iter()
            .map(|(name, _)| inferred.get(name).map(|ty| self.argument_type(*ty)))
            .collect();
    }

    fn mentions_parameter(&self, id: TypeId, params: &[GenericParameter]) -> bool {
        match self.type_store.get(id) {
            TypeKind::Named(name) => params.iter().any(|(p, _)| p == name),
            TypeKind::GenericInstance(_, items) | TypeKind::Tuple(items) => {
                items.iter().any(|id| self.mentions_parameter(*id, params))
            }
            TypeKind::Callable(items, ret) => {
                self.mentions_parameter(*ret, params)
                    || items.iter().any(|id| self.mentions_parameter(*id, params))
            }
            _ => false,
        }
    }

    // Return the arguments already analyzed for inference. The caller checks
    // every argument against the resulting concrete signature.
    pub(super) fn specialize_call(
        &mut self,
        call: &mut CallExpr,
        expected: Type,
        span: SimpleSpan,
        resolving: &mut HashSet<Symbol>,
    ) -> Result<HashSet<usize>, Located<SemanticError>> {
        let mut analyzed = HashSet::new();
        if let ExprKind::Access(receiver, member) = &mut call.callee.kind {
            self.analyze_expr(receiver, resolving);
            let Some((name, mut outer)) = self.generic_method(receiver.ty, *member) else {
                self.resolve_access(&mut call.callee, resolving);
                return Ok(analyzed);
            };
            if let Some(args) = &mut call.generic_args {
                outer.append(args);
                *args = outer;
            }
            let ExprKind::Access(receiver, _) =
                std::mem::replace(&mut call.callee.kind, ExprKind::Variable(name))
            else {
                unreachable!()
            };
            call.args.insert(0, *receiver);
            analyzed.insert(0);
        }
        let Some((id, template)) = self.call_template(call) else {
            self.analyze_callee(&mut call.callee, resolving);
            return Ok(analyzed);
        };
        let StmtKind::Fn(f) = &template.kind else {
            unreachable!()
        };
        let proto = &f.borrow().prototype;
        let params = proto.generic_params.as_ref().unwrap();
        let receiver_count = analyzed.len();
        if receiver_count > 0 && !proto.is_pub {
            return Err(Located::new(
                SemanticError::InvalidAccessExpression {
                    message: "Cannot access a non public method".into(),
                },
                span,
            ));
        }
        if proto.args.len() != call.args.len() {
            return Err(Located::new(
                SemanticError::MismatchedArgumentCount {
                    expected: proto.args.len() - receiver_count,
                    found: call.args.len() - receiver_count,
                },
                span,
            ));
        }

        let args = if let Some(args) = call.generic_args.take() {
            args
        } else {
            let mut inferred = HashMap::new();
            if !matches!(
                expected.get_kind(&self.type_store),
                TypeKind::Unknown | TypeKind::Invalid
            ) {
                self.infer_from(proto.ty, expected, &mut inferred);
            }
            for (index, ((_, pattern), arg)) in proto.args.iter().zip(&mut call.args).enumerate() {
                if !self.mentions_parameter(pattern.get_id(), params)
                    || matches!(arg.kind, ExprKind::Closure(_))
                {
                    continue;
                }
                if analyzed.insert(index) {
                    self.analyze_expr(arg, resolving);
                }
                if !matches!(
                    arg.ty.get_kind(&self.type_store),
                    TypeKind::UnresolvedLiteral(_)
                ) {
                    self.default_unresolved_in_expr(arg);
                    self.infer_from(*pattern, arg.ty, &mut inferred);
                }
            }
            // A typed argument constrains literals even when it comes later.
            for ((_, pattern), arg) in proto.args.iter().zip(&mut call.args) {
                if let TypeKind::Named(name) = pattern.get_kind(&self.type_store)
                    && params.iter().any(|(p, _)| p == name)
                    && !inferred.contains_key(name)
                {
                    self.default_unresolved_in_expr(arg);
                    self.infer_from(*pattern, arg.ty, &mut inferred);
                }
            }
            // Infer from ordinary arguments first, then use those types to
            // check lambdas. Their results may fix still-unknown parameters.
            for (index, ((_, pattern), arg)) in proto.args.iter().zip(&mut call.args).enumerate() {
                if !self.mentions_parameter(pattern.get_id(), params) {
                    continue;
                }
                let ExprKind::Closure(closure) = &arg.kind else {
                    continue;
                };
                let concrete = self.substitute_type(
                    pattern,
                    &inferred.iter().map(|(&name, ty)| (name, ty)).collect(),
                );
                if let TypeKind::Callable(inputs, output) =
                    concrete.get_kind(&self.type_store).clone()
                {
                    let mut closure = closure.borrow_mut();
                    let span = concrete.span;
                    let mut supply = |slot: &mut Type, id| {
                        if matches!(slot.get_kind(&self.type_store), TypeKind::Unknown)
                            && !self.mentions_parameter(id, params)
                        {
                            let target = Type::new(id, span);
                            self.resolve_type(&target, &None, resolving);
                            *slot = self.argument_type(target);
                        }
                    };
                    for ((_, ty), id) in closure.prototype.args.iter_mut().zip(inputs) {
                        supply(ty, id);
                    }
                    supply(&mut closure.prototype.ty, output);
                }
                self.analyze_expr(arg, resolving);
                analyzed.insert(index);
                if !matches!(arg.ty.get_kind(&self.type_store), TypeKind::Invalid) {
                    self.infer_from(*pattern, arg.ty, &mut inferred);
                }
            }
            params
                .iter()
                .map(|(name, _)| {
                    inferred
                        .get(name)
                        .map(|ty| self.argument_type(*ty))
                        .ok_or_else(|| {
                            Located::new(
                                SemanticError::CannotInferType {
                                    name: name.to_string(),
                                },
                                span,
                            )
                        })
                })
                .collect::<Result<Vec<_>, _>>()?
        };
        let key = (id, self.resolve_arguments(params, &args, span)?);
        let (name, ty) = if let Some(cached) = self.function_cache.get(&key) {
            *cached
        } else {
            let substitutions = params.iter().map(|(name, _)| *name).zip(&args).collect();
            let concrete = self.substitute_stmt(&template, &substitutions);
            let StmtKind::Fn(f) = &concrete.kind else {
                unreachable!()
            };
            let name = self.specialized_name(proto.name, &args);
            let ty = {
                let mut f = f.borrow_mut();
                f.prototype.name = name;
                f.prototype.generic_params = None;
                self.resolve_signature(&f.prototype, resolving);
                let kind = TypeKind::Function(Rc::new(f.prototype.function_type(None)));
                Type::new(self.type_store.add(kind), span)
            };
            // Publish the signature before checking the body for recursive calls.
            self.function_cache.insert(key, (name, ty));
            self.pending_stmts.push((concrete, None));
            (name, ty)
        };
        call.callee.kind = ExprKind::Variable(name);
        call.callee.ty = ty;
        Ok(analyzed)
    }
}
