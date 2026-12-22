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
        let i64_ty = Type::new(
            type_store.add(TypeKind::Builtin(BuiltinType::Int(64))),
            SimpleSpan::dummy(file_id),
        );
        Hoister {
            main_function: Rc::new(RefCell::new(Function {
                prototype: Prototype {
                    name: Symbol::intern("main"),
                    args: vec![],
                    modes: vec![],
                    ty: i64_ty,
                    is_extern: true,
                    is_pub: false,
                    is_static: false,
                    generic_params: None,
                },
                body: vec![],
            })),
            file_id,
            type_store,
        }
    }

    pub fn hoist(&mut self, ast: &mut Vec<Stmt>) -> Result<(), Located<SemanticError>> {
        let mut new_ast = Vec::new();
        for stmt in ast.drain(..) {
            if let Some(hoisted) = self.hoist_stmt(stmt)? {
                new_ast.push(hoisted);
            }
        }

        let dummy_span = SimpleSpan::dummy(self.file_id);
        let i64_ty = Type::new(
            self.type_store.add(TypeKind::Builtin(BuiltinType::Int(64))),
            dummy_span,
        );
        self.main_function.borrow_mut().body.push(Stmt::new(
            StmtKind::Return(Some(Expr::new(
                ExprKind::Literal(ast::Literal::Int(0)),
                i64_ty,
                dummy_span,
            ))),
            dummy_span,
        ));
        new_ast.push(Stmt::new(
            StmtKind::Fn(self.main_function.clone()),
            dummy_span,
        ));

        *ast = new_ast;
        Ok(())
    }

    fn hoist_stmt(&mut self, stmt: Stmt) -> Result<Option<Stmt>, Located<SemanticError>> {
        match stmt.kind {
            StmtKind::VarDecl(name, _, ty, rhs) => {
                if let Some(rhs) = rhs {
                    let assign = self.create_main_function_assignment(name, ty, rhs);
                    self.main_function.borrow_mut().body.push(assign);
                }
                Ok(Some(Stmt::new(StmtKind::GlobalDecl((name, ty)), stmt.span)))
            }
            StmtKind::Expr(..)
            | StmtKind::If { .. }
            | StmtKind::While(..)
            | StmtKind::For { .. } => {
                self.main_function.borrow_mut().body.push(stmt);
                Ok(None)
            }
            StmtKind::Fn(..) | StmtKind::Prototype(..) => Ok(Some(stmt)),
            _ => Err(Located::new(
                SemanticError::InvalidTopLevelStatement {
                    message: "Only variable declarations, expressions, if statements, while loops, for loops, functions, and prototypes are allowed at the top level".to_string(),
                },
                SimpleSpan::dummy(self.file_id),
            )),
        }
    }

    fn create_main_function_assignment(&mut self, name: Symbol, ty: Type, rhs: Expr) -> Stmt {
        let span = rhs.span;
        let nil = Type::new(
            self.type_store.add(TypeKind::Nil),
            SimpleSpan::dummy(self.file_id),
        );
        Stmt::new(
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
        )
    }
}
