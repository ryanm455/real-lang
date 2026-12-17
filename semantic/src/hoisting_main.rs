use std::{cell::RefCell, rc::Rc};

use errors::{FileId, Located, SemanticError, SimpleSpan};
use symbols::interner::Symbol;
use syntax::{
    ast::{self, BinOp, BinOpExpr, Expr, ExprKind, Function, Prototype, Stmt, StmtKind},
    ty::{BuiltinType, Type, TypeKind},
    type_provider::TypeStorage,
};

pub fn hoist_main(
    ast: &mut Vec<Stmt>,
    file_id: FileId,
    type_store: TypeStorage,
) -> Result<TypeStorage, Located<SemanticError>> {
    let mut hoister = Hoister::new(file_id, type_store);
    hoister.hoist(ast)?;
    Ok(hoister.type_store)
}

pub struct Hoister {
    main_function: Rc<RefCell<Function>>,
    file_id: FileId,
    type_store: TypeStorage,
}

impl Hoister {
    pub fn new(file_id: FileId, mut type_store: TypeStorage) -> Self {
        Hoister {
            main_function: RefCell::new(Function {
                prototype: Prototype {
                    name: Symbol::intern("main"),
                    args: vec![],
                    modes: vec![],
                    ty: Type::new(
                        type_store.add(TypeKind::Builtin(BuiltinType::Int(64))),
                        SimpleSpan::dummy(file_id),
                    ),
                    is_extern: true,
                    is_pub: false,
                    is_static: false,
                    generic_params: None,
                },
                body: vec![],
            })
            .into(),
            file_id,
            type_store,
        }
    }

    pub fn hoist(&mut self, ast: &mut Vec<Stmt>) -> Result<(), Located<SemanticError>> {
        let mut new_ast = Vec::new();
        for stmt in ast.drain(..) {
            let hoisted = self.hoist_stmt(stmt)?;
            new_ast.extend(hoisted);
        }

        let dummy_span = SimpleSpan::dummy(self.file_id);

        self.main_function.borrow_mut().body.push(Stmt {
            kind: StmtKind::Return(Some(Expr {
                kind: ExprKind::Literal(ast::Literal::Int(0)),
                ty: Type::new(
                    self.type_store.add(TypeKind::Builtin(BuiltinType::Int(64))),
                    dummy_span,
                ),
                span: dummy_span,
            })),
            span: dummy_span,
        });

        new_ast.push(Stmt {
            kind: StmtKind::Fn(self.main_function.clone()),
            span: dummy_span,
        });

        *ast = new_ast;
        Ok(())
    }

    fn hoist_stmt(&mut self, stmt: Stmt) -> Result<Vec<Stmt>, Located<SemanticError>> {
        match stmt.kind {
            StmtKind::VarDecl(n, _, ty, e) => {
                if let Some(rhs) = e {
                    let main_fn_assign = self.create_main_function_assignment(n, ty, rhs);
                    self.main_function
                        .borrow_mut()
                        .body
                        .push(main_fn_assign);
                }

                Ok(vec![Stmt {
                    kind: StmtKind::GlobalDecl((n, ty)),
                    span: stmt.span,
                }])
            }
            StmtKind::Expr(..) | StmtKind::If { .. } | StmtKind::While(..) | StmtKind::For { .. } => {
                self.main_function.borrow_mut().body.push(stmt);
                Ok(vec![])
            }
            StmtKind::Fn(..) | StmtKind::Prototype(..) => Ok(vec![stmt]),
            _ => Err(Located::new(
                SemanticError::InvalidTopLevelStatement {
                    message: "Only variable declarations, expressions, if statements, while loops, for loops, functions, and prototypes are allowed at the top level".to_string(),
                },
                SimpleSpan::new(0, 0, self.file_id),
            )),
        }
    }

    fn create_main_function_assignment(&mut self, n: Symbol, ty: Type, rhs: Expr) -> Stmt {
        let span = rhs.span;
        Stmt {
            kind: StmtKind::Expr(Expr {
                kind: ExprKind::BinOp(BinOpExpr {
                    lhs: Box::new(Expr {
                        kind: ExprKind::Variable(n),
                        ty,
                        span,
                    }),
                    op: BinOp::Assign,
                    rhs: Box::new(rhs.clone()),
                }),
                ty: Type::new(
                    self.type_store.add(TypeKind::Nil),
                    SimpleSpan::dummy(self.file_id),
                ),
                span,
            }),
            span,
        }
    }
}
