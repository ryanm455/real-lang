use std::{cell::RefCell, rc::Rc};

use chumsky::error::Simple;
use symbols::interner::Symbol;
use syntax::{
    ast::{self, BinOp, BinOpExpr, Expr, ExprKind, Function, Prototype, Stmt},
    ty::Type,
};

pub fn hoist_main(ast: &mut Vec<Stmt>) -> Result<(), Vec<Simple<String>>> {
    let mut hoister = Hoister::new();
    hoister.hoist(ast).map_err(|e| vec![e])?;
    Ok(())
}

pub struct Hoister {
    main_function: Rc<RefCell<Function>>,
}

impl Hoister {
    pub fn new() -> Self {
        Hoister {
            main_function: RefCell::new(Function {
                prototype: Prototype {
                    name: Symbol::intern("main"),
                    args: vec![],
                    ty: Type::Int,
                    is_extern: true,
                    is_pub: false,
                },
                body: vec![],
            })
            .into(),
        }
    }

    pub fn hoist<'a>(
        &mut self,
        ast: &'a mut Vec<Stmt>,
    ) -> Result<&'a mut Vec<Stmt>, Simple<String>> {
        let mut new_ast = Vec::new();
        for stmt in ast.drain(..) {
            let hoisted = self.hoist_stmt(stmt)?;
            new_ast.extend(hoisted);
        }

        self.main_function
            .borrow_mut()
            .body
            .push(Stmt::Return(Some(Expr {
                kind: ExprKind::Literal(ast::Literal::Int(0)),
                ty: Type::Int,
            })));
        new_ast.push(syntax::ast::Stmt::Fn(self.main_function.clone()));
        *ast = new_ast;
        Ok(ast)
    }

    fn hoist_stmt(&mut self, stmt: Stmt) -> Result<Vec<Stmt>, Simple<String>> {
        match stmt {
            Stmt::VarDecl(n, _, ty, e) => {
                let expr_ty = e.clone().map_or(Type::Unknown, |e| e.ty);
                let ty = expr_ty.or(&ty);

                if let Some(rhs) = e {
                    self.main_function.borrow_mut().body.push(Stmt::Expr(Expr {
                        kind: ExprKind::BinOp(BinOpExpr {
                            lhs: Box::new(Expr {
                                kind: ExprKind::Variable(n),
                                ty: ty.clone(),
                            }),
                            op: BinOp::Assign,
                            rhs: Box::new(rhs),
                        }),
                        ty: Type::Nil,
                    }));
                }

                Ok(vec![Stmt::GlobalDecl((n, ty.clone()))])
            }
            Stmt::Expr(..) | Stmt::If { .. } | Stmt::While(..) | Stmt::For { .. } => {
                self.main_function.borrow_mut().body.push(stmt);
                Ok(vec![])
            }
            Stmt::Fn(..) | Stmt::Prototype(..) => Ok(vec![stmt]),
            _ => unreachable!(),
        }
    }
}
