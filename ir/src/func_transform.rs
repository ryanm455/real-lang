use symbols::interner::Symbol;
use syntax::ast;
use syntax::type_provider::TypeStorage;

use crate::builder::IrBuilder;
use crate::global_builder::IrType;
use crate::invalid_ir;
use crate::ir::{Ir, IrExpr, IrExprKind};
use errors::{IRError, Located};

struct IterationInfo {
    continue_bb: Symbol,
    break_bb: Symbol,
}

pub fn func_transform(
    builder: &mut IrBuilder<Ir>,
    ast: &[ast::Stmt],
    type_store: &TypeStorage,
) -> Result<(), Located<IRError>> {
    FuncTransformer::new(builder, type_store).transform(ast)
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
        self.transform_stmts(ast.iter().cloned())
    }

    fn transform_stmts(
        &mut self,
        stmts: impl IntoIterator<Item = ast::Stmt>,
    ) -> Result<(), Located<IRError>> {
        for stmt in stmts {
            self.transform_stmt(stmt)?;
        }
        Ok(())
    }

    fn transform_exprs(&mut self, exprs: Vec<ast::Expr>) -> Result<Vec<IrExpr>, Located<IRError>> {
        exprs
            .into_iter()
            .map(|e| self.transform_expr(e))
            .collect()
    }

    fn transform_stmt(&mut self, stmt: ast::Stmt) -> Result<(), Located<IRError>> {
        match stmt.kind {
            ast::StmtKind::If { cond, body, r#else } => self.transform_if_else(cond, body, r#else),
            ast::StmtKind::ExternBlock(block) => self.transform_stmts(block),
            ast::StmtKind::Return(expr) => {
                let arg = expr.map(|e| self.transform_expr(e)).transpose()?;
                self.builder.insert_stmt(Ir::Return(arg))
            }
            ast::StmtKind::While(cond, body) => self.transform_loop(None, cond, None, body),
            ast::StmtKind::For {
                init,
                cond,
                inc,
                body,
            } => self.transform_loop(Some(*init), cond, Some(inc), body),
            ast::StmtKind::Expr(expr) => {
                let ir = Ir::Expr(self.transform_expr(expr)?);
                self.builder.insert_stmt(ir)
            }
            ast::StmtKind::Break | ast::StmtKind::Continue => {
                let is_break = matches!(stmt.kind, ast::StmtKind::Break);
                let bb = self.iteration_stack.last().ok_or_else(|| {
                    invalid_ir(
                        stmt.span,
                        if is_break {
                            "Break statement outside of loop"
                        } else {
                            "Continue statement outside of loop"
                        },
                    )
                })?;
                self.builder.insert_stmt(Ir::Jump(if is_break {
                    bb.break_bb
                } else {
                    bb.continue_bb
                }))
            }
            ast::StmtKind::VarDecl(name, mutable, ty, val) => {
                let ir = Ir::VarDecl(
                    name,
                    mutable,
                    IrType::from_type(ty.get_kind(self.type_store), self.type_store),
                    val.map(|e| self.transform_expr(e)).transpose()?,
                );
                self.builder.insert_stmt(ir)
            }
            i => Err(invalid_ir(stmt.span, format!("Unsupported statement: {i}"))),
        }
    }

    fn transform_expr(&mut self, expr: ast::Expr) -> Result<IrExpr, Located<IRError>> {
        let ty = IrType::from_type(expr.ty.get_kind(self.type_store), self.type_store);
        let kind = match expr.kind {
            ast::ExprKind::Sequence(effects, value) => IrExprKind::Sequence(
                self.transform_exprs(effects)?,
                Box::new(self.transform_expr(*value)?),
            ),
            ast::ExprKind::Temporary(value, name, cleanup) => IrExprKind::Temporary(
                Box::new(self.transform_expr(*value)?),
                name,
                self.transform_exprs(cleanup)?,
            ),
            ast::ExprKind::Copy(value) => {
                IrExprKind::Copy(Box::new(self.transform_expr(*value)?))
            }
            ast::ExprKind::Record(fields)
            | ast::ExprKind::StructInstantiation(ast::StructInstantiationExpr { fields, .. }) => {
                IrExprKind::Record(
                    fields
                        .into_iter()
                        .map(|(name, value)| self.transform_expr(value).map(|e| (name, e)))
                        .collect::<Result<_, _>>()?,
                )
            }
            ast::ExprKind::Array(exprs) => IrExprKind::Array(self.transform_exprs(exprs)?),
            ast::ExprKind::UnaryOp(u) => match u.op {
                ast::UnaryOp::Pos => return self.transform_expr(*u.rhs),
                op => {
                    return Err(invalid_ir(
                        expr.span,
                        format!("Unsupported unary operation: {op:?}"),
                    ));
                }
            },
            ast::ExprKind::BinOp(ast::BinOpExpr {
                lhs,
                op: ast::BinOp::Assign,
                rhs,
            }) => IrExprKind::BinOpAssign(
                Box::new(self.transform_expr(*lhs)?),
                Box::new(self.transform_expr(*rhs)?),
            ),
            ast::ExprKind::Call(call) => IrExprKind::Call(
                Box::new(self.transform_expr(*call.callee)?),
                self.transform_exprs(call.args)?,
            ),
            ast::ExprKind::Index(lhs, idx) => IrExprKind::Index(
                Box::new(self.transform_expr(*lhs)?),
                Box::new(self.transform_expr(*idx)?),
            ),
            ast::ExprKind::Variable(var) => IrExprKind::Variable(var),
            ast::ExprKind::Literal(lit) => IrExprKind::Literal(lit),
            ast::ExprKind::Access(lhs, symbol) => {
                IrExprKind::Access(Box::new(self.transform_expr(*lhs)?), symbol)
            }
            ast::ExprKind::Tuple(fields) => IrExprKind::Record(
                fields
                    .into_iter()
                    .enumerate()
                    .map(|(i, value)| {
                        self.transform_expr(value)
                            .map(|e| (Symbol::intern(&i.to_string()), e))
                    })
                    .collect::<Result<_, _>>()?,
            ),
            ast::ExprKind::Ternary { .. } => {
                return Err(invalid_ir(expr.span, "Unsupported expression: Ternary"));
            }
            i => return Err(invalid_ir(expr.span, format!("Unsupported expression: {i}"))),
        };
        Ok(IrExpr { kind, ty })
    }

    fn transform_if_else(
        &mut self,
        cond: ast::Expr,
        body: Vec<ast::Stmt>,
        r#else: Vec<ast::Stmt>,
    ) -> Result<(), Located<IRError>> {
        let then_bb = self.builder.create_block();
        let else_bb = self.builder.create_block();
        let merge_bb = self.builder.create_block();

        let cond = self.transform_expr(cond)?;
        self.builder.insert_stmt(Ir::Brif(cond, then_bb, else_bb))?;

        self.builder.switch_to_block(then_bb)?;
        self.transform_stmts(body)?;
        self.builder.insert_stmt(Ir::Jump(merge_bb))?;

        self.builder.switch_to_block(else_bb)?;
        self.transform_stmts(r#else)?;
        self.builder.insert_stmt(Ir::Jump(merge_bb))?;

        self.builder.switch_to_block(merge_bb)
    }

    fn transform_loop(
        &mut self,
        init: Option<ast::Stmt>,
        cond: ast::Expr,
        inc: Option<ast::Expr>,
        body: Vec<ast::Stmt>,
    ) -> Result<(), Located<IRError>> {
        let header_bb = self.builder.create_block();
        let body_bb = self.builder.create_block();
        let end_bb = self.builder.create_block();
        let next_bb = if inc.is_some() {
            self.builder.create_block()
        } else {
            header_bb
        };

        if let Some(init) = init {
            self.transform_stmt(init)?;
        }
        self.builder.insert_stmt(Ir::Jump(header_bb))?;
        self.builder.switch_to_block(header_bb)?;
        let cond = self.transform_expr(cond)?;
        self.builder.insert_stmt(Ir::Brif(cond, body_bb, end_bb))?;

        self.iteration_stack.push(IterationInfo {
            continue_bb: next_bb,
            break_bb: end_bb,
        });
        self.builder.switch_to_block(body_bb)?;
        self.transform_stmts(body)?;
        self.builder.insert_stmt(Ir::Jump(next_bb))?;
        self.iteration_stack.pop();

        if let Some(inc) = inc {
            self.builder.switch_to_block(next_bb)?;
            let ir = Ir::Expr(self.transform_expr(inc)?);
            self.builder.insert_stmt(ir)?;
            self.builder.insert_stmt(Ir::Jump(header_bb))?;
        }
        self.builder.switch_to_block(end_bb)
    }
}
