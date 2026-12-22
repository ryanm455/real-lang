//! Experimental lowering for inspecting typed programs. The native backend
//! consumes the typed AST directly, independently of this module.
use errors::{FileId, IRError, Located, SimpleSpan};
use syntax::{ast::Stmt, type_provider::TypeStorage};

pub mod ir;

mod builder;
mod func_transform;
mod global_builder;
mod transform;

pub use global_builder::GlobalBuilder;

pub(crate) fn invalid_ir(span: SimpleSpan, message: impl Into<String>) -> Located<IRError> {
    Located::new(
        IRError::InvalidIR {
            message: message.into(),
        },
        span,
    )
}

pub fn compile_ir(
    ast: &[Stmt],
    file_id: FileId,
    type_store: &TypeStorage,
) -> Result<GlobalBuilder<ir::Ir>, Located<IRError>> {
    transform::transform(ast, file_id, type_store)
}

#[cfg(test)]
mod tests {
    use super::*;
    use syntax::ast::StmtKind;

    #[test]
    fn inspection_preserves_the_input_and_shared_bodies() {
        let (ast, store) =
            syntax::parse("test.rl", "fn sample() { ret; }", TypeStorage::new()).unwrap();
        let output = compile_ir(&ast, FileId::new("test.rl"), &store).unwrap();
        assert!(output.to_string().contains("sample"));
        let StmtKind::Fn(f) = &ast[0].kind else {
            panic!()
        };
        assert_eq!(f.borrow().body.len(), 1);
    }

    #[test]
    fn unsupported_nested_expression_keeps_its_span() {
        use errors::SimpleSpan;
        use syntax::{
            ast::{Expr, ExprKind, Literal, Stmt},
            ty::{BuiltinType, Type, TypeKind},
        };

        let file = FileId::new("test.rl");
        let (ast, mut store) =
            syntax::parse("test.rl", "fn sample() { ret; }", TypeStorage::new()).unwrap();
        let span = SimpleSpan::new(14, 17, file);
        let outer_span = SimpleSpan::new(13, 18, file);
        let int_ty = Type::new(store.add(TypeKind::Builtin(BuiltinType::Int(64))), span);
        let bool_ty = Type::new(store.add(TypeKind::Builtin(BuiltinType::Bool)), span);
        let tuple_ty = Type::new(store.add(TypeKind::Tuple(vec![int_ty.get_id()])), outer_span);
        let literal = |value| Expr::new(ExprKind::Literal(Literal::Int(value)), int_ty, span);
        let nested = Expr::new(
            ExprKind::Ternary {
                cond: Box::new(Expr::new(
                    ExprKind::Literal(Literal::Bool(true)),
                    bool_ty,
                    span,
                )),
                then: Box::new(literal(1)),
                r#else: Box::new(literal(2)),
            },
            int_ty,
            span,
        );
        let array = Expr::new(ExprKind::Array(vec![nested]), tuple_ty, outer_span);
        let StmtKind::Fn(f) = &ast[0].kind else {
            panic!()
        };
        f.borrow_mut()
            .body
            .insert(0, Stmt::new(StmtKind::Expr(array), outer_span));
        let Err(error) = compile_ir(&ast, file, &store) else {
            panic!("unsupported node was accepted by experimental inspection");
        };
        assert_eq!(error.span, span);
        assert!(
            error
                .value
                .to_string()
                .contains("Unsupported expression: Ternary")
        );
    }
}
