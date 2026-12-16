use super::*;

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
    pub(super) fn check_function_declarations(&self) -> Result<(), Vec<Located<SemanticError>>> {
        let mut checker = Analyzer::new(self.file_id, self.type_store.clone());
        checker.symbol_table = self.symbol_table.clone();
        checker.function_templates = self.function_templates.clone();
        checker.instantiation_cache = self.instantiation_cache.clone();
        checker.specializations = self.specializations.clone();
        // Nested blocks belong to the declaration, not an outer emission pass.
        checker.analysis_depth = 1;

        let mut templates: Vec<_> = self.function_templates.values().collect();
        templates.sort_by_key(|stmt| stmt.span.start);
        for template in templates {
            let StmtKind::Fn(f) = &template.kind else {
                unreachable!()
            };
            let proto = &f.borrow().prototype;
            let mut resolving = HashSet::new();
            let mut arguments = HashMap::new();
            for &(parameter, bound) in proto.generic_params.as_ref().unwrap() {
                let ty = checker.abstract_parameter(proto.name, parameter, bound, &mut resolving);
                arguments.insert(parameter, ty);
            }
            let substitutions = arguments.iter().map(|(&name, ty)| (name, ty)).collect();
            let mut declaration = checker.substitute_stmt(template, &substitutions);
            let result = checker.analyze_stmt(&mut declaration, &mut resolving);
            // Break the temporary method -> receiver reference cycles.
            for ty in arguments.values() {
                if let TypeKind::CompositeDefinition(def) = ty.get_kind(&checker.type_store) {
                    def.borrow_mut().methods.clear();
                }
            }
            result?;
            let StmtKind::Fn(f) = &declaration.kind else {
                unreachable!()
            };
            let f = f.borrow();
            if !matches!(f.prototype.ty.get_kind(&checker.type_store), TypeKind::Nil)
                && !f.body.iter().any(definitely_returns)
            {
                checker.errors.push(Located::new(
                    SemanticError::InvalidOperation {
                        message: "Missing return on a reachable path".into(),
                    },
                    template.span,
                ));
            }
        }
        if checker.errors.is_empty() {
            Ok(())
        } else {
            Err(checker.errors)
        }
    }

    // A parameter has a unique nominal identity, no fields, and exactly the
    // requirements of its bound. Resolve Self separately for every parameter.
    fn abstract_parameter(
        &mut self,
        function: Symbol,
        parameter: Symbol,
        bound: Type,
        resolving: &mut HashSet<Symbol>,
    ) -> Type {
        let name = Symbol::intern(&format!("{function}.{parameter}"));
        self.abstract_parameters.insert(name);
        let def = Rc::new(RefCell::new(SyntaxCompositeType {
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
            bound.span,
        );
        if let TypeKind::Protocol(protocol) = bound.get_kind(&self.type_store).clone() {
            def.borrow_mut().conformances.push(protocol.clone());
            for requirement in &protocol.borrow().methods {
                let mut method = (**requirement).clone();
                for (_, arg) in &mut method.params {
                    *arg = self.requirement_type(*arg, &def, resolving);
                }
                method.return_type = self.requirement_type(method.return_type, &def, resolving);
                method.is_pub = true;
                method.parent = Some(def.clone());
                def.borrow_mut()
                    .methods
                    .push((method.name, Rc::new(method)));
            }
        }
        ty
    }

    pub(super) fn specialized_name(&self, name: Symbol, generic_args: &[Type]) -> Symbol {
        let arguments = generic_args
            .iter()
            .map(|t| self.type_store.describe(t.get_kind(&self.type_store)))
            .collect::<Vec<_>>()
            .join(", ");
        Symbol::intern(&format!("{name}<{arguments}>"))
    }

    pub(super) fn resolve_arguments(
        &mut self,
        generic_params: &[(Symbol, Type)],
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
        for ((parameter, bound), arg) in generic_params.iter().zip(generic_args) {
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
            if let TypeKind::Protocol(protocol) = bound.get_kind(&self.type_store) {
                let conforms = match kind {
                    TypeKind::CompositeDefinition(def) | TypeKind::CompositeInstance(def) => def
                        .borrow()
                        .conformances
                        .iter()
                        .any(|p| Rc::ptr_eq(p, protocol)),
                    _ => false,
                };
                if !conforms {
                    return Err(Located::new(
                        SemanticError::ProtocolConstraint {
                            actual: self.type_store.describe(kind),
                            protocol: protocol.borrow().name.to_string(),
                            parameter: parameter.to_string(),
                        },
                        span,
                    ));
                }
            }
            args.push(resolved);
        }
        Ok(args)
    }

    pub(super) fn register_template(&mut self, stmt: &Stmt) -> bool {
        let params = match &stmt.kind {
            StmtKind::Struct(def) => def.generic_params.clone(),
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
        for (param, bound) in params {
            if !seen.insert(param) {
                self.errors.push(Located::new(
                    SemanticError::InvalidTypeDeclaration {
                        message: format!("Duplicate type parameter {param}"),
                    },
                    bound.span,
                ));
            }
            let error = match bound.get_kind(&self.type_store) {
                TypeKind::Generic(_) => continue,
                TypeKind::Named(name) => match self.symbol_table.lookup(name) {
                    Some(ty) if matches!(ty.get_kind(&self.type_store), TypeKind::Protocol(_)) => {
                        self.type_store.set(bound.get_id(), ty.get_id());
                        continue;
                    }
                    Some(_) => SemanticError::NotAProtocol {
                        name: name.to_string(),
                    },
                    None => SemanticError::ProtocolNotFound {
                        name: name.to_string(),
                    },
                },
                other => SemanticError::NotAProtocol {
                    name: self.type_store.describe(other),
                },
            };
            self.errors.push(Located::new(error, bound.span));
        }
        true
    }

    fn infer_from(&self, pattern: Type, actual: Type, inferred: &mut HashMap<Symbol, Type>) {
        match pattern.get_kind(&self.type_store) {
            TypeKind::Named(name) => {
                inferred.entry(*name).or_insert(actual);
            }
            TypeKind::GenericInstance(base, parameters) => {
                if let TypeKind::Named(name) = self.type_store.get(*base)
                    && let TypeKind::CompositeInstance(def) | TypeKind::CompositeDefinition(def) =
                        actual.get_kind(&self.type_store)
                    && let Some((origin, args)) = self.specializations.get(&def.borrow().name)
                    && origin == name
                {
                    for (id, arg) in parameters.iter().zip(args) {
                        self.infer_from(Type::new(*id, pattern.span), *arg, inferred);
                    }
                }
            }
            TypeKind::Tuple(items) => {
                if let TypeKind::Tuple(types) = actual.get_kind(&self.type_store) {
                    for (item, ty) in items.iter().zip(types) {
                        self.infer_from(
                            Type::new(*item, pattern.span),
                            Type::new(*ty, actual.span),
                            inferred,
                        );
                    }
                }
            }
            _ => (),
        }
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

    fn mentions_parameter(&self, id: TypeId, params: &[(Symbol, Type)]) -> bool {
        match self.type_store.get(id) {
            TypeKind::Named(name) => params.iter().any(|(p, _)| p == name),
            TypeKind::GenericInstance(_, items) | TypeKind::Tuple(items) => {
                items.iter().any(|id| self.mentions_parameter(*id, params))
            }
            _ => false,
        }
    }

    // Return the arguments already analyzed for inference. The caller checks
    // every argument against the resulting concrete signature.
    pub(super) fn specialize_call(
        &mut self,
        call: &mut CallExpr,
        span: SimpleSpan,
        resolving: &mut HashSet<Symbol>,
    ) -> Result<HashSet<usize>, Located<SemanticError>> {
        let mut analyzed = HashSet::new();
        let Some((id, template)) = self.call_template(call) else {
            self.analyze_expr(&mut call.callee, resolving);
            return Ok(analyzed);
        };
        let StmtKind::Fn(f) = &template.kind else {
            unreachable!()
        };
        let proto = &f.borrow().prototype;
        let params = proto.generic_params.as_ref().unwrap();
        if proto.args.len() != call.args.len() {
            return Err(Located::new(
                SemanticError::MismatchedArgumentCount {
                    expected: proto.args.len(),
                    found: call.args.len(),
                },
                span,
            ));
        }

        let args = if let Some(args) = call.generic_args.take() {
            args
        } else {
            let mut inferred = HashMap::new();
            for (index, ((_, pattern), arg)) in proto.args.iter().zip(&mut call.args).enumerate() {
                if !self.mentions_parameter(pattern.get_id(), params) {
                    continue;
                }
                analyzed.insert(index);
                self.analyze_expr(arg, resolving);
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
