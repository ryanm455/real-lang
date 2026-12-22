//! Expression checking, operators, calls, member access, and struct construction.

use super::*;

impl Analyzer {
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
                .method(symbol)
                .filter(|f| !f.is_static && f.params.len() == 2)
                .cloned(),
            _ => None,
        }
        .ok_or_else(|| {
            let message = match kind {
                TypeKind::Composite(cid) => {
                    let name = self.type_store.composite(*cid).name;
                    if self.type_store.abstract_parameters.contains_key(cid) {
                        format!("Type parameter {name} has no declared requirement for `{symbol}`")
                    } else {
                        format!(
                            "Method not found in struct {}: {symbol}",
                            self.type_store.describe(kind)
                        )
                    }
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

    pub(super) fn check_expected(&mut self, expr: &mut Expr, target: Type) {
        self.analyze_expected(expr, target);
        self.coerce_expr_error(expr, &target);
    }

    pub(super) fn analyze_defaulted(&mut self, expr: &mut Expr) {
        self.analyze_expr(expr);
        self.default_unresolved_in_expr(expr);
    }

    pub(super) fn fill_closure_types(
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

    pub(super) fn report_error_and_set_invalid(&mut self, message: impl Into<String>, expr: &Expr) {
        self.errors.push(Diagnostic::error(expr.span, message));
        let invalid_id = self.type_store.add(TypeKind::Invalid);
        self.type_store.set(expr.ty.get_id(), invalid_id);
    }

    pub(super) fn analyze_callee(&mut self, callee: &mut Expr) {
        // A direct call names a declaration; using that same name as an
        // ordinary expression materializes a checked function address.
        if let ExprKind::Variable(name) = callee.kind
            && let Some(ty) = self.lookup_value(&name)
            && matches!(ty.get_kind(&self.type_store), TypeKind::Function(_))
            && !self.function_templates.contains_key(&ty.get_id())
        {
            self.type_store.set(callee.ty.get_id(), ty.get_id());
        } else {
            self.analyze_expr(callee);
        }
    }

    fn analyze_variable(&mut self, expr: &mut Expr, name: Symbol) -> Result<(), String> {
        let Some(&binding) = self.symbol_table.lookup(&name) else {
            return Err(format!("Undeclared variable: {name}"));
        };
        let resolve = |this: &mut Self, ty: Type| {
            if matches!(ty.get_kind(&this.type_store), TypeKind::Named(_)) {
                *this.resolve_type(&ty, None)
            } else {
                ty
            }
        };
        let id = match binding {
            Binding::Type(ty) => {
                if self.aliases.contains_key(&ty.get_id()) {
                    return Err(format!(
                        "Invalid operation: Type alias {name} is not a value"
                    ));
                }
                let ty = resolve(self, ty);
                if let TypeKind::Composite(cid) = *ty.get_kind(&self.type_store) {
                    self.type_store.add(TypeKind::TypeValue(cid))
                } else {
                    ty.get_id()
                }
            }
            Binding::Value(ty) => {
                if self.function_templates.contains_key(&ty.get_id()) {
                    return Err(format!(
                        "Invalid operation: Generic function {name} requires a direct call"
                    ));
                }
                let ty = resolve(self, ty);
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
                    expr.kind = ExprKind::FunctionValue(name);
                    self.type_store.add(kind)
                } else {
                    ty.get_id()
                }
            }
        };
        self.type_store.set(expr.ty.get_id(), id);
        Ok(())
    }

    pub(super) fn analyze_expr<'a>(&mut self, expr: &'a mut Expr) -> &'a Type {
        if let Some((name, case)) = self.enum_call(expr) {
            if let Err(error) = self.construct_case(expr, name, case) {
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
                if let Err(errors) = self.analyze_fn(function) {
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
            ExprKind::Try { .. } => {
                self.report_error_and_set_invalid(
                    "Use try as a complete local initializer or statement; bind its value first",
                    expr,
                );
            }
            ExprKind::Match(m) => match self.check_match(m, expr.ty, expr.span) {
                Ok(ty) => expr.ty = ty,
                Err(err) => self.report_error_and_set_invalid(err.message, expr),
            },
            ExprKind::Literal(syntax::ast::Literal::Str(text)) => {
                if let Some(ty) = self.lookup_type(&Symbol::intern("String"))
                    && let TypeKind::Composite(cid) = *ty.get_kind(&self.type_store)
                    && let Some(storage) = self.resolve_member_type(cid, Symbol::intern("Storage"))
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
                self.resolve_type(&literal_type, None);
                self.type_store.set(expr.ty.get_id(), literal_type.get_id());
            }
            ExprKind::Variable(name) => {
                let name = *name;
                if let Err(msg) = self.analyze_variable(expr, name) {
                    self.report_error_and_set_invalid(msg, expr);
                }
            }
            ExprKind::BinOp(op)
                if matches!(op.op, BinOp::Assign) && matches!(op.lhs.kind, ExprKind::Index(..)) =>
            {
                let ExprKind::BinOp(op) = expr.take_kind() else {
                    unreachable!()
                };
                let ExprKind::Index(receiver, index) = op.lhs.kind else {
                    unreachable!()
                };
                expr.kind = self.subscript(receiver, *index, Some(*op.rhs));
                return self.analyze_expr(expr);
            }
            ExprKind::BinOp(op) => {
                self.analyze_expr(&mut op.lhs);
                if matches!(op.op, BinOp::Assign) {
                    self.check_expected(&mut op.rhs, op.lhs.ty);
                    self.type_store.set(expr.ty.get_id(), op.lhs.ty.get_id());
                } else if matches!(op.op, BinOp::And | BinOp::Or) {
                    self.convert_condition(&mut op.lhs);
                    self.analyze_expr(&mut op.rhs);
                    self.convert_condition(&mut op.rhs);
                    self.type_store.set(expr.ty.get_id(), op.lhs.ty.get_id());
                } else {
                    self.analyze_expr(&mut op.rhs);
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
                    let ExprKind::BinOp(op) = expr.take_kind() else {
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
                self.analyze_expr(&mut op.rhs);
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
                if let Some(result) = self.buffer_call(call_expr, expr.span) {
                    match result {
                        Ok(ty) => expr.ty = ty,
                        Err(error) => self.report_error_and_set_invalid(error.message, expr),
                    }
                    return &expr.ty;
                }
                let analyzed = match self.specialize_call(call_expr, expr.ty, expr.span) {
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
                        self.check_expected(arg, param.ty);
                    } else {
                        self.coerce_expr_error(arg, &param.ty);
                    }
                }
                self.type_store
                    .set(expr.ty.get_id(), function.return_type.get_id());
            }
            ExprKind::Index(..) => {
                // Subscripts use the same receiver, visibility and argument checks as methods.
                let ExprKind::Index(receiver, index) = expr.take_kind() else {
                    unreachable!()
                };
                expr.kind = self.subscript(receiver, *index, None);
                return self.analyze_expr(expr);
            }
            ExprKind::Ternary { cond, then, r#else } => {
                self.analyze_expr(cond);
                self.convert_condition(cond);
                let expected = expr.ty;
                if matches!(expected.get_kind(&self.type_store), TypeKind::Unknown) {
                    self.analyze_defaulted(then);
                    self.check_expected(r#else, then.ty);
                    self.type_store.set(expr.ty.get_id(), then.ty.get_id());
                } else {
                    self.check_expected(then, expected);
                    self.check_expected(r#else, expected);
                }
            }
            ExprKind::Array(items) => match self.array_literal(items, expr.ty, expr.span) {
                Ok(ty) => expr.ty = ty,
                Err(error) => self.report_error_and_set_invalid(error.message, expr),
            },
            ExprKind::Tuple(exprs) => {
                let mut types = Vec::new();
                for expr in exprs {
                    types.push(*self.analyze_expr(expr));
                }
                let tuple_type = self.type_store.add(TypeKind::Tuple(
                    types.into_iter().map(|t| t.get_id()).collect(),
                ));
                self.type_store.set(expr.ty.get_id(), tuple_type);
            }
            ExprKind::StructInstantiation(inst) => match self.constructor(inst, expr.span, None) {
                Ok(ty) => expr.ty = ty,
                Err(err) => self.report_error_and_set_invalid(err.message, expr),
            },
            ExprKind::Access(lhs, _) => {
                self.analyze_expr(lhs);
                self.resolve_access(expr);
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

    pub(super) fn resolve_access(&mut self, expr: &mut Expr) {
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
                let def = self.type_store.composite(cid);
                if let Some(element) = array_element
                    && member == "[]"
                    && self.type_store.requires_drop(element)
                    && let Some(method) = def.method(*field_name)
                {
                    let mut getter = (**method).clone();
                    getter.borrows_result = true;
                    expr.ty = Type::new(
                        self.type_store.add(TypeKind::Function(Rc::new(getter))),
                        expr.span,
                    );
                    return;
                }
                if let Some(field_ty) = def.field_type(*field_name) {
                    self.resolve_type(&field_ty, None);
                    self.type_store.set(expr.ty.get_id(), field_ty.get_id());
                } else if let Some(method_ty) = def.method(*field_name).cloned() {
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
                    let msg = if self.type_store.abstract_parameters.contains_key(&cid) {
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
                } else if def.field(*field_name).is_some() {
                    self.report_error_and_set_invalid(
                        "Invalid access expression: Cannot access a non static field",
                        expr,
                    );
                } else if let Some(method_ty) = def.method(*field_name).cloned() {
                    if !method_ty.is_static {
                        self.report_error_and_set_invalid(
                            "Invalid access expression: Cannot access a non static field",
                            expr,
                        );
                    } else {
                        let fn_ty = self.type_store.add(TypeKind::Function(method_ty));
                        self.type_store.set(expr.ty.get_id(), fn_ty);
                    }
                } else if let Some(ty) = self.resolve_member_type(cid, *field_name) {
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

    pub(super) fn analyze_expected(&mut self, expr: &mut Expr, target: Type) {
        if let ExprKind::Closure(f) = &mut expr.kind
            && let TypeKind::Callable(params, ret) = target.get_kind(&self.type_store).clone()
        {
            self.fill_closure_types(f, &params, ret, |_, id| Some(Type::new(id, target.span)));
        }

        self.provide_context(expr, target);
        self.analyze_expr(expr);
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

    pub(super) fn constructor(
        &mut self,
        inst: &mut StructInstantiationExpr,
        span: SimpleSpan,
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
        let base_def = self.type_store.composite(base_id);
        if base_def.name.as_str() == "File" && !self.can_access_file_storage(span) {
            return Err(crate::invalid(
                span,
                "Use File.openRead or File.openWrite to open a file",
            ));
        }
        enums::check_constructor(base_def, case, inst.fields.len(), span)?;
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
            && let Some(template) = base_def.template.clone()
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
            let args = self.infer_generic_args(params, items, None, &mut analyzed_indices, span)?;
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
        let def = self.type_store.composite(cid);
        inst.name = def.name;
        let fields = def.fields.clone();
        for (name, field) in &mut inst.fields {
            let Some((_, ty, _)) = fields.iter().find(|(key, _, _)| key == name) else {
                return Err(Diagnostic::error(
                    field.span,
                    format!("Field not found in struct {}: {name}", inst.name),
                ));
            };
            if !analyzed.contains(name) {
                self.check_expected(field, *ty);
            } else {
                self.coerce_expr_error(field, ty);
            }
        }
        Ok(concrete)
    }

    pub(super) fn instantiate_struct(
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

    pub(super) fn build_struct(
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
        self.populate_members(&new_struct_stmt);
        (concrete, new_struct_stmt)
    }
}
