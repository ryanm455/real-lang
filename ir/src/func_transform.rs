use symbols::interner::Symbol;
use syntax::ast;
use syntax::type_provider::TypeStorage;

use crate::builder::IrBuilder;
use crate::global_builder::IrType;
use crate::ir::{Ir, IrExpr, IrExprKind};
use errors::{IRError, Located};

struct IterationInfo {
    // add names in the future so you can break/continue a specific loop like Kotlin
    continue_bb: Symbol,
    break_bb: Symbol,
}

pub fn func_transform(
    builder: &mut IrBuilder<Ir>,
    ast: &[ast::Stmt],
    type_store: &TypeStorage,
) -> Result<(), Located<IRError>> {
    let transformer = FuncTransformer::new(builder, type_store);
    transformer.transform(ast)?;
    Ok(())
}

pub struct FuncTransformer<'a> {
    builder: &'a mut IrBuilder<Ir>,
    iteration_stack: Vec<IterationInfo>,
    type_store: &'a TypeStorage,
}

impl<'b> FuncTransformer<'b> {
    pub fn new(builder: &'b mut IrBuilder<Ir>, type_store: &'b TypeStorage) -> Self {
        Self {
            builder,
            iteration_stack: Vec::new(),
            type_store,
        }
    }

    pub fn transform(mut self, ast: &[ast::Stmt]) -> Result<(), Located<IRError>> {
        let init_block = self.builder.create_block();
        self.builder.switch_to_block(init_block)?;

        for stmt in ast.iter().cloned() {
            self.transform_stmt(stmt)?;
        }

        Ok(())
    }

    fn transform_stmt(&mut self, stmt: ast::Stmt) -> Result<(), Located<IRError>> {
        match stmt.kind {
            ast::StmtKind::If { cond, body, r#else } => {
                Ok(self.transform_if_else(cond, body, r#else.map(|b| *b))?)
            }
            ast::StmtKind::ExternBlock(block) => {
                for stmt in block {
                    self.transform_stmt(stmt)?;
                }
                Ok(())
            }
            ast::StmtKind::Return(expr) => {
                let arg = expr.map(|e| self.transform_expr(e)).transpose()?;
                self.builder.insert_stmt(Ir::Return(arg))?;
                Ok(())
            }
            ast::StmtKind::While(expr, vec) => Ok(self.transform_while(expr, vec)?),
            ast::StmtKind::For {
                init,
                cond,
                inc,
                body,
            } => Ok(self.transform_for(*init, cond, inc, body)?),
            ast::StmtKind::Expr(expr) => {
                let ir = Ir::Expr(self.transform_expr(expr)?);
                self.builder.insert_stmt(ir)?;
                Ok(())
            }
            ast::StmtKind::Break => {
                let bb = self.iteration_stack.last().ok_or_else(|| {
                    Located::new(
                        IRError::InvalidIR {
                            message: "Break statement outside of loop".to_string(),
                        },
                        stmt.span,
                    )
                })?;
                self.builder.insert_stmt(Ir::Jump(bb.break_bb))?;
                Ok(())
            }
            ast::StmtKind::Continue => {
                let bb = self.iteration_stack.last().ok_or_else(|| {
                    Located::new(
                        IRError::InvalidIR {
                            message: "Continue statement outside of loop".to_string(),
                        },
                        stmt.span,
                    )
                })?;
                self.builder.insert_stmt(Ir::Jump(bb.continue_bb))?;
                Ok(())
            }
            ast::StmtKind::VarDecl(name, mutable, ty, val) => {
                let ir = Ir::VarDecl(
                    name,
                    mutable,
                    IrType::from_type(ty.get_kind(self.type_store), self.type_store),
                    val.map(|e| self.transform_expr(e)).transpose()?,
                );
                self.builder.insert_stmt(ir)?;
                Ok(())
            }
            i => Err(Located::new(
                IRError::InvalidIR {
                    message: format!("Unsupported statement: {}", i),
                },
                stmt.span,
            )),
        }
    }

    fn transform_expr(&mut self, expr: ast::Expr) -> Result<IrExpr, Located<IRError>> {
        let ty: IrType = IrType::from_type(expr.ty.get_kind(self.type_store), self.type_store);
        match expr.kind {
            ast::ExprKind::Sequence(effects, value) => Ok(IrExpr {
                kind: IrExprKind::Sequence(
                    effects
                        .into_iter()
                        .map(|e| self.transform_expr(e))
                        .collect::<Result<_, _>>()?,
                    Box::new(self.transform_expr(*value)?),
                ),
                ty,
            }),
            ast::ExprKind::Temporary(value, name, cleanup) => Ok(IrExpr {
                kind: IrExprKind::Temporary(
                    Box::new(self.transform_expr(*value)?),
                    name,
                    cleanup
                        .into_iter()
                        .map(|e| self.transform_expr(e))
                        .collect::<Result<_, _>>()?,
                ),
                ty,
            }),
            ast::ExprKind::Copy(value) => Ok(IrExpr {
                kind: IrExprKind::Copy(Box::new(self.transform_expr(*value)?)),
                ty,
            }),
            ast::ExprKind::Record(fields) => Ok(IrExpr {
                kind: IrExprKind::Record(
                    fields
                        .into_iter()
                        .map(|(name, value)| self.transform_expr(value).map(|expr| (name, expr)))
                        .collect::<Result<_, _>>()?,
                ),
                ty, // Assign the converted type
            }),
            ast::ExprKind::StructInstantiation(ast::StructInstantiationExpr { fields, .. }) => {
                Ok(IrExpr {
                    kind: IrExprKind::Record(
                        fields
                            .into_iter()
                            .map(|(name, value)| {
                                self.transform_expr(value).map(|expr| (name, expr))
                            })
                            .collect::<Result<_, _>>()?,
                    ),
                    ty, // Assign the converted type
                })
            }
            ast::ExprKind::Array(exprs) => Ok(IrExpr {
                kind: IrExprKind::Array(
                    exprs
                        .into_iter()
                        .map(|value| self.transform_expr(value))
                        .collect::<Result<_, _>>()?,
                ),
                ty, // Assign the converted type
            }),
            ast::ExprKind::UnaryOp(i) => match i.op {
                ast::UnaryOp::Neg => Err(Located::new(
                    IRError::InvalidIR {
                        message: "Unsupported unary operation: Neg".to_string(),
                    },
                    expr.span,
                )),
                ast::UnaryOp::Not => Err(Located::new(
                    IRError::InvalidIR {
                        message: "Unsupported unary operation: Not".to_string(),
                    },
                    expr.span,
                )),
                ast::UnaryOp::Pos => Ok(self.transform_expr(*i.rhs)?),
            },
            ast::ExprKind::BinOp(ast::BinOpExpr {
                lhs,
                op: ast::BinOp::Assign,
                rhs,
            }) => Ok(IrExpr {
                kind: IrExprKind::BinOpAssign(
                    Box::new(self.transform_expr(*lhs)?),
                    Box::new(self.transform_expr(*rhs)?),
                ),
                ty, // Assign the converted type
            }),
            ast::ExprKind::Call(call) => self.transform_call(*call.callee, call.args, ty), // Pass converted type to transform_call
            ast::ExprKind::Index(lhs, idx) => Ok(IrExpr {
                kind: IrExprKind::Index(
                    Box::new(self.transform_expr(*lhs)?),
                    Box::new(self.transform_expr(*idx)?),
                ),
                ty, // Assign the converted type
            }),
            ast::ExprKind::Variable(var) => Ok(IrExpr {
                kind: IrExprKind::Variable(var),
                ty, // Assign the converted type
            }),
            ast::ExprKind::Literal(lit) => Ok(IrExpr {
                kind: IrExprKind::Literal(lit),
                ty, // Assign the converted type
            }),
            ast::ExprKind::Ternary { .. } => Err(Located::new(
                IRError::InvalidIR {
                    message: "Unsupported expression: Ternary".to_string(),
                },
                expr.span,
            )),
            ast::ExprKind::Access(lhs, symbol) => Ok(IrExpr {
                kind: IrExprKind::Access(Box::new(self.transform_expr(*lhs)?), symbol),
                ty, // Assign the converted type
            }),
            ast::ExprKind::Tuple(fields) => Ok(IrExpr {
                kind: IrExprKind::Record(
                    fields
                        .into_iter()
                        .enumerate()
                        .map(|(i, value)| {
                            self.transform_expr(value)
                                .map(|expr| (Symbol::intern(&i.to_string()), expr))
                        })
                        .collect::<Result<_, _>>()?,
                ),
                ty, // Assign the converted type
            }),
            i => Err(Located::new(
                IRError::InvalidIR {
                    message: format!("Unsupported expression: {}", i),
                },
                expr.span,
            )),
        }
    }

    fn transform_if_else(
        &mut self,
        cond: ast::Expr,
        body: Vec<ast::Stmt>,
        r#else: Option<ast::Stmt>,
    ) -> Result<(), Located<IRError>> {
        let then_bb = self.builder.create_block();
        let else_bb = self.builder.create_block();
        let merge_bb = self.builder.create_block();

        let cond = self.transform_expr(cond)?;
        self.builder.insert_stmt(Ir::Brif(cond, then_bb, else_bb))?;

        self.builder.seal_block(else_bb)?;
        self.builder.seal_block(then_bb)?;

        self.builder.switch_to_block(then_bb)?;

        for decl in body {
            self.transform_stmt(decl)?;
        }

        self.builder.insert_stmt(Ir::Jump(merge_bb))?;

        self.builder.switch_to_block(else_bb)?;

        if let Some(ast::Stmt {
            kind: ast::StmtKind::If { cond, body, r#else },
            ..
        }) = r#else
        {
            self.transform_if_else(cond, body, r#else.as_ref().map(|b| *b.clone()))?;
        } else if let Some(ast::Stmt {
            kind: ast::StmtKind::Else(body),
            ..
        }) = r#else
        {
            for decl in body {
                self.transform_stmt(decl)?;
            }
        }
        self.builder.insert_stmt(Ir::Jump(merge_bb))?;

        self.builder.seal_block(merge_bb)?;
        self.builder.switch_to_block(merge_bb)?;

        Ok(())
    }

    fn transform_call(
        &mut self,
        expr: ast::Expr,
        args: Vec<ast::Expr>,
        ty: IrType, // Now accepts IrType
    ) -> Result<IrExpr, Located<IRError>> {
        Ok(IrExpr {
            kind: IrExprKind::Call(
                Box::new(self.transform_expr(expr)?),
                args.into_iter()
                    .map(|value| self.transform_expr(value))
                    .collect::<Result<_, _>>()?,
            ),
            ty, // Assign the passed IrType
        })
    }

    fn transform_while(
        &mut self,
        cond: ast::Expr,
        body: Vec<ast::Stmt>,
    ) -> Result<(), Located<IRError>> {
        let header_bb = self.builder.create_block();
        let body_bb = self.builder.create_block();
        let end_bb = self.builder.create_block();

        self.builder.insert_stmt(Ir::Jump(header_bb))?;
        self.builder.switch_to_block(header_bb)?;

        let cond = self.transform_expr(cond)?;
        self.builder.insert_stmt(Ir::Brif(cond, body_bb, end_bb))?;

        self.iteration_stack.push(IterationInfo {
            continue_bb: header_bb,
            break_bb: end_bb,
        });
        self.builder.seal_block(body_bb)?;
        self.builder.switch_to_block(body_bb)?;

        for decl in body {
            self.transform_stmt(decl)?;
        }

        self.builder.insert_stmt(Ir::Jump(header_bb))?;
        self.iteration_stack.pop();

        self.builder.seal_block(header_bb)?;
        self.builder.seal_block(end_bb)?;
        self.builder.switch_to_block(end_bb)?;

        Ok(())
    }

    fn transform_for(
        &mut self,
        init: ast::Stmt,
        cond: ast::Expr,
        inc: ast::Expr,
        body: Vec<ast::Stmt>,
    ) -> Result<(), Located<IRError>> {
        let header_bb = self.builder.create_block();
        let body_bb = self.builder.create_block();
        let end_bb = self.builder.create_block();

        self.transform_stmt(init)?;

        self.builder.insert_stmt(Ir::Jump(header_bb))?;

        self.builder.switch_to_block(header_bb)?;

        let cond_ = self.transform_expr(cond)?;

        self.builder.insert_stmt(Ir::Brif(cond_, body_bb, end_bb))?;

        self.iteration_stack.push(IterationInfo {
            continue_bb: header_bb,
            break_bb: end_bb,
        });
        self.builder.seal_block(body_bb)?;
        self.builder.switch_to_block(body_bb)?;

        for decl in body {
            self.transform_stmt(decl)?;
        }

        self.transform_expr(inc)?;

        self.builder.insert_stmt(Ir::Jump(header_bb))?;
        self.iteration_stack.pop();

        self.builder.seal_block(header_bb)?;
        self.builder.seal_block(end_bb)?;
        self.builder.switch_to_block(end_bb)?;

        Ok(())
    }
}
