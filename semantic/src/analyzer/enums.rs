use super::*;
use crate::invalid;
use syntax::ast::{Literal, MatchExpr};

pub(super) fn check_constructor(
    def: &SyntaxCompositeType,
    case: Option<Symbol>,
    arity: usize,
    span: SimpleSpan,
) -> Result<(), Diagnostic> {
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
        def.field(case).is_some()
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
        let cid = self.lookup_struct_def(name)?;
        (!self.type_store.composite(cid).cases.is_empty()).then_some((name, *case))
    }

    pub(super) fn construct_case(
        &mut self,
        expr: &mut Expr,
        name: Symbol,
        case: Symbol,
    ) -> Result<(), Diagnostic> {
        let ExprKind::Call(call) = &mut expr.kind else {
            unreachable!()
        };
        let mut generic_args = call.generic_args.take();
        if generic_args.is_none() {
            generic_args = self.specialized_args(expr.ty, name);
        }
        let mut inst = StructInstantiationExpr {
            name,
            generic_args,
            fields: std::mem::take(&mut call.args)
                .into_iter()
                .map(|arg| (case, arg))
                .collect(),
        };
        expr.ty = self.constructor(&mut inst, expr.span, Some(case))?;
        if inst.fields.is_empty() {
            let nil = self.type_store.nil(expr.span);
            inst.fields.push((
                case,
                Expr::new(ExprKind::Literal(Literal::Nil), nil, expr.span),
            ));
        }
        expr.kind = ExprKind::Record(inst.fields);
        Ok(())
    }

    pub(super) fn analyze_try(&mut self, expr: &mut Expr) {
        let result = self.check_try(expr);
        match result {
            Ok(ty) => self.type_store.set(expr.ty.get_id(), ty.get_id()),
            Err(error) => self.report_error_and_set_invalid(error.message, expr),
        }
    }

    fn check_try(&mut self, expr: &mut Expr) -> Result<Type, Diagnostic> {
        let ExprKind::Try {
            operand, return_ty, ..
        } = &mut expr.kind
        else {
            unreachable!("called only for try expressions");
        };
        let result_name = Symbol::intern("Result");
        let Some(target) = self.return_type else {
            return Err(invalid(
                expr.span,
                "try requires an enclosing function returning Result",
            ));
        };
        let Some([_, target_error]): Option<[Type; 2]> = self
            .specialized_args(target, result_name)
            .and_then(|args| args.try_into().ok())
        else {
            return Err(invalid(
                expr.span,
                "try requires an enclosing function with a known Result return type",
            ));
        };
        self.analyze_defaulted(operand);
        if matches!(operand.ty.get_kind(&self.type_store), TypeKind::Invalid) {
            return Ok(operand.ty);
        }
        let Some([success, error]): Option<[Type; 2]> = self
            .specialized_args(operand.ty, result_name)
            .and_then(|args| args.try_into().ok())
        else {
            return Err(invalid(expr.span, "try requires a Result operand"));
        };
        if !self.type_store.equivalent(
            error.get_kind(&self.type_store),
            target_error.get_kind(&self.type_store),
        ) {
            return Err(invalid(
                expr.span,
                format!(
                    "try requires the same error type as the enclosing function: expected {}, found {}",
                    self.type_store
                        .describe(target_error.get_kind(&self.type_store)),
                    self.type_store.describe(error.get_kind(&self.type_store)),
                ),
            ));
        }
        *return_ty = Some(target);
        Ok(success)
    }

    pub(super) fn check_match(
        &mut self,
        m: &mut MatchExpr,
        expected: Type,
        span: SimpleSpan,
    ) -> Result<Type, Diagnostic> {
        let ty = *self.analyze_expr(&mut m.subject);
        let TypeKind::Composite(cid) = *ty.get_kind(&self.type_store) else {
            return Err(invalid(span, "Expected an enum value in match"));
        };
        let (cases, fields) = {
            let def = self.type_store.composite(cid);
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
                self.symbol_table.add_symbol(name, Binding::Value(*ty));
            }
            if let Some(target) = result {
                self.check_expected(&mut arm.value, target);
            } else {
                self.analyze_defaulted(&mut arm.value);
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
