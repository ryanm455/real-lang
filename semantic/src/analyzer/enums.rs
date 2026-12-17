use super::*;
use syntax::ast::{Literal, MatchExpr};

pub(super) fn invalid(span: SimpleSpan, message: impl Into<String>) -> Located<SemanticError> {
    Located::new(
        SemanticError::InvalidOperation {
            message: message.into(),
        },
        span,
    )
}

pub(super) fn check_constructor(
    def: &SyntaxCompositeType,
    case: Option<Symbol>,
    arity: usize,
    span: SimpleSpan,
) -> Result<(), Located<SemanticError>> {
    let Some(case) = case else {
        return if def.cases.is_empty() {
            Ok(())
        } else {
            Err(invalid(span, "Use a case constructor to create an enum"))
        };
    };
    let name = def.name;
    if !def.cases.contains(&case) {
        return Err(invalid(span, format!("Unknown case {name}.{case}")));
    }
    // Validate arity before inferring type arguments, including empty cases.
    let has_payload = if let Some(template) = &def.template {
        template
            .body
            .iter()
            .any(|s| matches!(s.kind, StmtKind::VarDecl(n, ..) if n == case))
    } else {
        def.fields.iter().any(|(n, _, _)| *n == case)
    };
    if arity != usize::from(has_payload) {
        let expected = if has_payload {
            "one payload"
        } else {
            "no payload"
        };
        return Err(invalid(
            span,
            format!("Case {name}.{case} expects {expected}"),
        ));
    }
    Ok(())
}

impl Analyzer {
    pub(super) fn enum_call(&self, expr: &Expr) -> Option<(Symbol, Symbol)> {
        let ExprKind::Call(call) = &expr.kind else {
            return None;
        };
        let ExprKind::Access(base, case) = &call.callee.kind else {
            return None;
        };
        let ExprKind::Variable(name) = base.kind else {
            return None;
        };
        let ty = self.symbol_table.lookup(&name)?;
        let TypeKind::CompositeDefinition(def) = ty.get_kind(&self.type_store) else {
            return None;
        };
        (!def.borrow().cases.is_empty()).then_some((name, *case))
    }

    pub(super) fn construct_case(
        &mut self,
        expr: &mut Expr,
        name: Symbol,
        case: Symbol,
        resolving: &mut HashSet<Symbol>,
    ) -> Result<(), Located<SemanticError>> {
        let ExprKind::Call(call) = &mut expr.kind else {
            unreachable!()
        };
        let mut generic_args = call.generic_args.take();
        if generic_args.is_none()
            && let TypeKind::CompositeInstance(target) = expr.ty.get_kind(&self.type_store)
            && let Some((origin, args)) = self.type_store.specializations.get(&target.borrow().name)
            && *origin == name
        {
            generic_args = Some(args.clone());
        }
        let mut inst = StructInstantiationExpr {
            name,
            generic_args,
            fields: std::mem::take(&mut call.args)
                .into_iter()
                .map(|arg| (case, arg))
                .collect(),
        };
        expr.ty = self.constructor(&mut inst, expr.span, resolving, Some(case))?;
        if inst.fields.is_empty() {
            let nil = Type::new(self.type_store.add(TypeKind::Nil), expr.span);
            inst.fields.push((
                case,
                Expr::new(ExprKind::Literal(Literal::Nil), nil, expr.span),
            ));
        }
        expr.kind = ExprKind::Record(inst.fields);
        Ok(())
    }

    pub(super) fn check_match(
        &mut self,
        m: &mut MatchExpr,
        expected: Type,
        span: SimpleSpan,
        resolving: &mut HashSet<Symbol>,
    ) -> Result<Type, Located<SemanticError>> {
        let ty = *self.analyze_expr(&mut m.subject, resolving);
        let TypeKind::CompositeInstance(def) = ty.get_kind(&self.type_store).clone() else {
            return Err(invalid(span, "Expected an enum value in match"));
        };
        let (cases, fields) = {
            let def = def.borrow();
            (def.cases.clone(), def.fields.clone())
        };
        if cases.is_empty() {
            return Err(invalid(span, "Expected an enum value in match"));
        }
        let mut seen = HashSet::new();
        let mut result =
            (!matches!(expected.get_kind(&self.type_store), TypeKind::Unknown)).then_some(expected);
        for arm in &mut m.arms {
            let case = arm.case;
            if !cases.contains(&case) {
                return Err(invalid(span, format!("Unknown case {case}")));
            }
            if !seen.insert(case) {
                return Err(invalid(span, format!("Duplicate match arm {case}")));
            }
            let field = fields.iter().find(|(n, _, _)| *n == case);
            if field.is_some() != arm.binding.is_some() {
                return Err(invalid(span, format!("Invalid payload binding for {case}")));
            }
            self.symbol_table.enter_scope();
            if let (Some(name), Some((_, ty, _))) = (arm.binding, field) {
                let value = self.convert_definition_to_instance(ty);
                self.symbol_table.add_symbol(name, value);
            }
            if let Some(target) = result {
                self.analyze_expected(&mut arm.value, target, resolving);
                self.coerce_expr_error(&mut arm.value, &target);
            } else {
                self.analyze_expr(&mut arm.value, resolving);
                self.default_unresolved_in_expr(&mut arm.value);
                result = Some(arm.value.ty);
            }
            self.symbol_table.exit_scope();
        }
        if let Some(case) = cases.iter().find(|c| !seen.contains(c)) {
            return Err(invalid(
                span,
                format!("Non-exhaustive match, missing case {case}"),
            ));
        }
        result.ok_or_else(|| invalid(span, "Expected at least one match arm"))
    }
}
