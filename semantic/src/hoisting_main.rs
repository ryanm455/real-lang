use errors::{Diagnostic, FileId, SimpleSpan};
use symbols::interner::Symbol;
use syntax::{
    ast::{self, BinOp, BinOpExpr, Expr, ExprKind, Function, Prototype, Stmt, StmtKind},
    ty::{BuiltinType, Type, TypeKind},
    type_provider::TypeStorage,
};

pub fn hoist_main(
    ast: &mut Vec<Stmt>,
    file_id: FileId,
    mut type_store: TypeStorage,
) -> Result<TypeStorage, Diagnostic> {
    let dummy_span = SimpleSpan::dummy(file_id);
    let mut new_ast = Vec::new();
    let mut main_body = Vec::new();

    for stmt in ast.drain(..) {
        match stmt.kind {
            StmtKind::VarDecl(name, _, ty, rhs) => {
                if let Some(rhs) = rhs {
                    let span = rhs.span;
                    let nil = type_store.nil(dummy_span);
                    main_body.push(Stmt::new(
                        StmtKind::Expr(Expr::new(
                            ExprKind::BinOp(BinOpExpr {
                                lhs: Box::new(Expr::new(ExprKind::Variable(name), ty, span)),
                                op: BinOp::Assign,
                                rhs: Box::new(rhs),
                            }),
                            nil,
                            span,
                        )),
                        span,
                    ));
                }
                new_ast.push(Stmt::new(StmtKind::GlobalDecl((name, ty)), stmt.span));
            }
            StmtKind::Block(..)
            | StmtKind::Expr(..)
            | StmtKind::If { .. }
            | StmtKind::While(..)
            | StmtKind::For { .. } => main_body.push(stmt),
            StmtKind::Fn(..) | StmtKind::Prototype(..) => new_ast.push(stmt),
            _ => {
                return Err(Diagnostic::error(
                    dummy_span,
                    "Invalid top level statement: Only variable declarations, expressions, if statements, while loops, for loops, functions, and prototypes are allowed at the top level",
                ));
            }
        }
    }

    let i64_ty = Type::new(
        type_store.add(TypeKind::Builtin(BuiltinType::Int(64))),
        dummy_span,
    );
    main_body.push(Stmt::new(
        StmtKind::Return(Some(Expr::new(
            ExprKind::Literal(ast::Literal::Int(0)),
            i64_ty,
            dummy_span,
        ))),
        dummy_span,
    ));
    new_ast.push(Stmt::new(
        StmtKind::Fn(Box::new(Function {
            prototype: Prototype {
                name: Symbol::intern("main"),
                params: vec![],
                ty: i64_ty,
                is_extern: true,
                is_pub: false,
                is_static: false,
                generic_params: None,
            },
            body: main_body,
        })),
        dummy_span,
    ));

    *ast = new_ast;
    Ok(type_store)
}
