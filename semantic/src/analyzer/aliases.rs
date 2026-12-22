use super::*;

/// A declaration is bound to an occurrence ID, rather than a name. The same
/// spelling may be shadowed, and each specialized owner has distinct aliases.
#[derive(Clone)]
pub(super) struct Alias {
    name: Symbol,
    params: Vec<Symbol>,
    target: Type,
    declaration: SimpleSpan,
    owner: Option<Rc<RefCell<SyntaxCompositeType>>>,
    pub(super) scope: Option<Rc<SymbolTable<Type>>>,
}

pub(super) type ExpandedPattern = (TypeId, Type, Option<Rc<SymbolTable<Type>>>);

impl Analyzer {
    pub(super) fn declare_alias(
        &mut self,
        name: Symbol,
        params: &[Symbol],
        target: Type,
        owner: Option<Rc<RefCell<SyntaxCompositeType>>>,
        span: SimpleSpan,
    ) -> Type {
        let mut seen = HashSet::new();
        for &param in params {
            if !seen.insert(param) || param.as_str() == "Self" {
                self.errors.push(Located::new(
                    SemanticError::InvalidTypeDeclaration {
                        message: format!("Invalid or duplicate alias parameter {param}"),
                    },
                    span,
                ));
            }
        }
        // Keep the declaration ID stable; only its uses redirect during
        // resolution. No alias reaches lowering as a distinct runtime type.
        let binding = Type::new(self.type_store.add(TypeKind::Unknown), span);
        self.aliases.insert(
            binding.get_id(),
            Alias {
                name,
                params: params.to_vec(),
                target,
                declaration: span,
                owner,
                scope: None,
            },
        );
        binding
    }

    pub(super) fn capture_aliases(&mut self, statements: &[Stmt]) {
        let mut scope = None;
        for statement in statements {
            if let StmtKind::Type(_, (name, _), _) = &statement.kind
                && let Some(binding) = self.symbol_table.lookup_in_current_scope(name)
            {
                let scope = scope.get_or_insert_with(|| Rc::new(self.symbol_table.clone()));
                if let Some(alias) = self.aliases.get_mut(&binding.get_id()) {
                    alias.scope = Some(scope.clone());
                }
            }
        }
    }

    // Generic inference can expand a transparent alias as a type pattern
    // without resolving its parameters to concrete types.
    pub(super) fn alias_pattern(&mut self, name: Symbol, args: &[Type]) -> Option<ExpandedPattern> {
        let binding = self.symbol_table.lookup(&name)?;
        let alias = self.aliases.get(&binding.get_id())?.clone();
        if alias.params.len() != args.len() {
            return None;
        }
        let id = binding.get_id();
        let substitutions = alias.params.iter().copied().zip(args).collect();
        Some((
            id,
            self.substitute_type(&alias.target, &substitutions),
            alias.scope,
        ))
    }

    pub(super) fn invalid_type(&mut self, span: SimpleSpan) -> Type {
        Type::new(self.type_store.add(TypeKind::Invalid), span)
    }

    pub(super) fn resolve_alias(
        &mut self,
        binding: Type,
        args: &[Type],
        span: SimpleSpan,
        resolving: &mut HashSet<Symbol>,
    ) -> Type {
        let Some(alias) = self.aliases.get(&binding.get_id()).cloned() else {
            return binding;
        };
        let name = alias.owner.as_ref().map_or_else(
            || alias.name.to_string(),
            |owner| format!("{}.{}", owner.borrow().name, alias.name),
        );
        if alias.params.len() != args.len() {
            self.errors.push(Located::new(
                SemanticError::InvalidTypeDeclaration {
                    message: format!(
                        "Type alias {name} expects {} type arguments, found {}",
                        alias.params.len(),
                        args.len(),
                    ),
                },
                span,
            ));
            return self.invalid_type(span);
        }
        // Codegen uses already-resolved non-generic associated witnesses.
        // Memoize those declaration IDs after resolving a fresh target.
        if args.is_empty() && !matches!(binding.get_kind(&self.type_store), TypeKind::Unknown) {
            return binding;
        }
        if !self.active_aliases.insert(alias.declaration) {
            self.errors.push(Located::new(
                SemanticError::CyclicTypeDefinition { name },
                span,
            ));
            return self.invalid_type(span);
        }

        let substitutions = alias.params.iter().copied().zip(args).collect();
        let target = self.substitute_type(&alias.target, &substitutions);
        // The target sees declaration-site names; the already resolved
        // arguments retain the caller's types. Make redirects on a fresh copy.
        let scope = alias.scope.map(|scope| (*scope).clone());
        let caller = scope.map(|scope| std::mem::replace(&mut self.symbol_table, scope));
        self.resolve_type(&target, &alias.owner, resolving);
        if let Some(caller) = caller {
            self.symbol_table = caller;
        }
        self.active_aliases.remove(&alias.declaration);
        if args.is_empty()
            && !matches!(
                target.get_kind(&self.type_store),
                TypeKind::Unknown | TypeKind::Invalid
            )
        {
            self.type_store.set(binding.get_id(), target.get_id());
        }
        target
    }

    pub(super) fn apply_type(
        &mut self,
        base: Type,
        args: &[Type],
        span: SimpleSpan,
        owner: &Option<Rc<RefCell<SyntaxCompositeType>>>,
        resolving: &mut HashSet<Symbol>,
    ) -> Type {
        match base.get_kind(&self.type_store).clone() {
            TypeKind::Named(name) => {
                let candidate = owner
                    .as_ref()
                    .and_then(|owner| owner.borrow().types.get(&name).copied())
                    .or_else(|| self.symbol_table.lookup(&name).copied());
                if let Some(binding) = candidate
                    && self.aliases.contains_key(&binding.get_id())
                {
                    return self.resolve_alias(binding, args, span, resolving);
                }
                match self.instantiate_struct(name, args, span) {
                    Ok(ty) => ty,
                    Err(error) => {
                        self.errors.push(error);
                        self.invalid_type(span)
                    }
                }
            }
            TypeKind::Access(obj, member) => {
                if let Some(binding) = self.member_binding(obj, member, span, owner, resolving) {
                    if self.aliases.contains_key(&binding.get_id()) {
                        self.resolve_alias(binding, args, span, resolving)
                    } else {
                        self.errors.push(Located::new(
                            SemanticError::NotAGenericType {
                                name: member.to_string(),
                            },
                            span,
                        ));
                        self.invalid_type(span)
                    }
                } else {
                    self.invalid_type(span)
                }
            }
            TypeKind::Invalid => self.invalid_type(span),
            other => {
                self.errors.push(Located::new(
                    SemanticError::NotAGenericType {
                        name: self.type_store.describe(&other),
                    },
                    span,
                ));
                self.invalid_type(span)
            }
        }
    }

    pub(super) fn member_binding(
        &mut self,
        obj: TypeId,
        field: Symbol,
        span: SimpleSpan,
        owner: &Option<Rc<RefCell<SyntaxCompositeType>>>,
        resolving: &mut HashSet<Symbol>,
    ) -> Option<Type> {
        let obj = Type::new(obj, span);
        self.resolve_type(&obj, owner, resolving);
        let error = match obj.get_kind(&self.type_store) {
            TypeKind::CompositeDefinition(def) | TypeKind::CompositeInstance(def) => {
                let def = def.borrow();
                if !self.type_store.is_stdlib_file(span.file_id)
                    && def.name.as_str() == "String"
                    && field.as_str() == "Storage"
                {
                    SemanticError::InvalidType {
                        message: "String storage is private".into(),
                    }
                } else if let Some(&binding) = def.types.get(&field) {
                    return Some(binding);
                } else {
                    SemanticError::TypeNotFound {
                        name: format!("{}.{field}", def.name),
                    }
                }
            }
            TypeKind::Invalid => return None,
            other => SemanticError::InvalidAccessExpression {
                message: format!("cannot access type member on `{other}`"),
            },
        };
        self.errors.push(Located::new(error, span));
        None
    }
}
