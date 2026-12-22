//! Type resolution, substitution, coercion, conformance, and literal defaulting.

use super::*;

impl Analyzer {
    pub(super) fn specialized_args(&self, ty: Type, origin: Symbol) -> Option<Vec<Type>> {
        let TypeKind::Composite(cid) = *ty.get_kind(&self.type_store) else {
            return None;
        };
        let (name, args) = self
            .type_store
            .specializations
            .get(&self.type_store.composite(cid).name)?;
        (*name == origin).then(|| args.clone())
    }

    pub(super) fn default_unresolved_literals(&mut self, ast: &mut [Stmt]) {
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

    pub(super) fn default_unresolved_in_expr(&mut self, expr: &mut Expr) {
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

    // Resolving Self redirects a type ID. Never redirect the shared
    // protocol declaration to its first conforming type.
    pub(super) fn requirement_type(&mut self, ty: Type, cp: CompositeId) -> Type {
        // Nested tuple and generic arguments also have mutable occurrence IDs.
        let local = self.substitute_type(&ty, &HashMap::new());
        self.resolve_type(&local, Some(cp));
        local
    }

    pub(super) fn check_conformance(&mut self, cp: CompositeId, span: SimpleSpan) {
        let (cp_name, protocols) = {
            let def = self.type_store.composite(cp);
            (def.name, def.conformances.clone())
        };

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
                    .method(required_method.name)
                    .cloned();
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
                    let required = self.requirement_type(required, cp);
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
    }

    pub(super) fn coerce_expr(&mut self, expr: &mut Expr, to_ty: &Type) -> bool {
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
            .method(Symbol::intern("init"))
            .filter(|f| f.params.len() == 1)
            .map(|f| f.params[0].ty)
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

    pub(super) fn coerce_expr_error(&mut self, expr: &mut Expr, to_ty: &Type) {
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

    pub(super) fn convert_condition(&mut self, cond: &mut Expr) {
        let target_ty = self.lookup_type(&Symbol::intern("Bool")).unwrap();
        self.coerce_expr_error(cond, &target_ty);
    }

    pub(super) fn substitute_type(
        &mut self,
        ty: &Type,
        substitution_map: &HashMap<Symbol, &Type>,
    ) -> Type {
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

    pub(super) fn substitute_stmts(
        &mut self,
        stmts: &[Stmt],
        substitution_map: &HashMap<Symbol, &Type>,
    ) -> Vec<Stmt> {
        stmts
            .iter()
            .map(|stmt| self.substitute_stmt(stmt, substitution_map))
            .collect()
    }

    pub(super) fn substitute_stmt(
        &mut self,
        stmt: &Stmt,
        substitution_map: &HashMap<Symbol, &Type>,
    ) -> Stmt {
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

    pub(super) fn resolve_member_type(&mut self, owner: CompositeId, name: Symbol) -> Option<Type> {
        let ty = self.type_store.composite(owner).types.get(&name).copied()?;
        if self.aliases.contains_key(&ty.get_id()) {
            return Some(self.resolve_alias(ty, &[], ty.span));
        }
        self.resolve_type(&ty, Some(owner));
        Some(ty)
    }

    pub(super) fn resolve_type<'a>(
        &mut self,
        ty: &'a Type,
        self_struct_def: Option<CompositeId>,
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
                    self.resolve_alias(member, &[], ty.span).get_id()
                } else if self.resolving.contains(&name) {
                    self.fail_type(format!("Cyclic type definition: {name}"), ty.span)
                        .get_id()
                } else if let Some(resolved_ty) = self.lookup_type(&name) {
                    if self.aliases.contains_key(&resolved_ty.get_id()) {
                        self.resolve_alias(resolved_ty, &[], ty.span).get_id()
                    } else {
                        self.resolving.insert(name);
                        let id = self.resolve_type(&resolved_ty, self_struct_def).get_id();
                        self.resolving.remove(&name);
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
                    self.resolve_type(arg, self_struct_def);
                }
                let applied = self.apply_type(base_type, &arg_types, ty.span, self_struct_def);
                self.type_store.set(ty.get_id(), applied.get_id());
            }
            TypeKind::Callable(..) | TypeKind::Tuple(..) => {
                current_type_kind.for_each_child(|id| {
                    self.resolve_type(&Type::new(id, ty.span), self_struct_def);
                });
            }
            TypeKind::Access(obj_id, field) => {
                let result = match self.member_binding(obj_id, field, ty.span, self_struct_def) {
                    Some(binding) => self.resolve_alias(binding, &[], ty.span),
                    None => self.invalid_type(ty.span),
                };
                self.type_store.set(ty.get_id(), result.get_id());
            }
            _ => (),
        };

        ty
    }
}
