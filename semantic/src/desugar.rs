use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use chumsky::error::Simple;
use symbols::interner::Symbol;
use syntax::ast::{CompositeType, Expr, ExprKind, Stmt};
use syntax::ty::Type;

pub fn desugar(ast: &mut Vec<Stmt>) -> Result<(), Vec<Simple<String>>> {
    let mut desugarer = Desugarer::new();
    desugarer.desugar(ast).map_err(|e| vec![e])?;
    Ok(())
}

#[derive(Default)]
pub struct Desugarer {
    composites: HashMap<Symbol, CompositeType>,
}

impl Desugarer {
    pub fn new() -> Self {
        Desugarer::default()
    }

    pub fn desugar<'a>(
        &mut self,
        ast: &'a mut Vec<Stmt>,
    ) -> Result<&'a mut Vec<Stmt>, Simple<String>> {
        let mut new_ast = Vec::new();
        for stmt in ast.drain(..) {
            let desugared_stmts = self.desugar_stmt(stmt)?;
            new_ast.extend(desugared_stmts);
        }
        *ast = new_ast;
        Ok(ast)
    }

    fn desugar_stmt(&mut self, stmt: Stmt) -> Result<Vec<Stmt>, Simple<String>> {
        // desurgar function calls
        match stmt {
            Stmt::Struct(struct_stmt) => self.desugar_struct(struct_stmt),
            Stmt::Type(_) => Ok(vec![]),
            Stmt::If {
                cond,
                mut body,
                r#else,
            } => {
                let cond = self.desugar_expr(cond)?;
                let body = self.desugar(&mut body)?.to_vec();
                let r#else = r#else.map(|e| self.desugar_stmt(*e)).transpose()?;

                Ok(vec![Stmt::If {
                    cond,
                    body,
                    r#else: r#else.map(|mut v| Box::new(v.remove(0))),
                }])
            }
            Stmt::ExternBlock(block) => Ok(self.desugar_extern_block(block)?),
            Stmt::Else(mut vec) => Ok(vec![(Stmt::Else(self.desugar(&mut vec)?.to_vec()))]),
            Stmt::Return(expr) => Ok(vec![Stmt::Return(
                expr.map(|e| self.desugar_expr(e)).transpose()?,
            )]),
            Stmt::While(expr, mut vec) => Ok(vec![Stmt::While(
                self.desugar_expr(expr)?,
                self.desugar(&mut vec)?.to_vec(),
            )]),
            Stmt::For {
                init,
                cond,
                inc,
                mut body,
            } => Ok(vec![Stmt::For {
                init: Box::new(self.desugar_stmt(*init)?.into_iter().next().unwrap()),
                cond: self.desugar_expr(cond)?,
                inc: self.desugar_expr(inc)?,
                body: self.desugar(&mut body)?.to_vec(),
            }]),
            Stmt::VarDecl(o, m, t, e) => Ok(vec![
                (Stmt::VarDecl(o, m, t, e.map(|e| self.desugar_expr(e)).transpose()?)),
            ]),
            Stmt::Expr(expr) => Ok(vec![(Stmt::Expr(self.desugar_expr(expr)?))]),
            Stmt::Fn(ref f) => {
                let mut borrowed = f.borrow_mut();
                self.desugar(&mut borrowed.body)?;
                Ok(vec![Stmt::Fn(f.clone())])
            }
            Stmt::Break | Stmt::Continue | Stmt::Prototype(..) => Ok(vec![stmt]),
            _ => unreachable!(),
        }
    }

    fn desugar_expr(&mut self, expr: Expr) -> Result<Expr, Simple<String>> {
        match expr.kind {
            ExprKind::StructInstantiation(struct_name, fields) => {
                self.desugar_struct_instantiation(struct_name, fields, expr.ty)
            }
            ExprKind::Array(vec) => Ok(Expr {
                kind: ExprKind::Array(
                    vec.into_iter()
                        .map(|v| self.desugar_expr(v))
                        .collect::<Result<Vec<_>, _>>()?,
                ),
                ty: expr.ty,
            }),
            ExprKind::UnaryOp(mut op) => {
                op.rhs = Box::new(self.desugar_expr(*op.rhs)?);
                Ok(Expr {
                    kind: ExprKind::UnaryOp(op),
                    ty: expr.ty,
                })
            }
            ExprKind::BinOp(mut op) => {
                op.lhs = Box::new(self.desugar_expr(*op.lhs)?);
                op.rhs = Box::new(self.desugar_expr(*op.rhs)?);
                Ok(Expr {
                    kind: ExprKind::BinOp(op),
                    ty: expr.ty,
                })
            }
            ExprKind::Call(expr, vec) => self.desugar_call(*expr, vec),
            ExprKind::Index(lhs, idx) => Ok(Expr {
                kind: ExprKind::Index(
                    Box::new(self.desugar_expr(*lhs)?),
                    Box::new(self.desugar_expr(*idx)?),
                ),
                ty: expr.ty,
            }),
            ExprKind::Ternary { .. } | ExprKind::Record(..) => todo!(),
            ExprKind::Literal(_) | ExprKind::Variable(_) | ExprKind::Access(_, _) => Ok(expr),
        }
    }

    fn desugar_extern_block(&mut self, block: Vec<Stmt>) -> Result<Vec<Stmt>, Simple<String>> {
        for b in block.iter() {
            match b {
                Stmt::Prototype(p) => {
                    p.borrow_mut().is_extern = true;
                }
                _ => unreachable!(),
            }
        }

        Ok(block)
    }

    fn desugar_struct_instantiation(
        &mut self,
        struct_name: Symbol,
        fields: Vec<(Symbol, Expr)>,
        ty: Type,
    ) -> Result<Expr, Simple<String>> {
        // First, extract all the necessary information from composite
        let field_info: Vec<(Symbol, Option<Expr>)> = {
            let composite = self.composites.get(&struct_name).unwrap();
            composite
                .body
                .iter()
                .filter_map(|stmt| {
                    if let Stmt::VarDecl(name, _, _, default_expr) = stmt {
                        Some((name.clone(), default_expr.clone()))
                    } else {
                        None
                    }
                })
                .collect()
        };

        // Now process each field
        let desugared_fields = field_info
            .into_iter()
            .map(|(name, default_expr)| {
                let field_expr = fields
                    .iter()
                    .find(|(field_name, _)| field_name == &name)
                    .map(|(_, expr)| expr.clone())
                    .or(default_expr);

                let desugared = self.desugar_expr(field_expr.unwrap())?;
                Ok((name, desugared))
            })
            .collect::<Result<Vec<_>, Simple<String>>>()?;

        Ok(Expr {
            kind: ExprKind::Record(desugared_fields),
            ty,
        })
    }

    fn desugar_call(&mut self, expr: Expr, args: Vec<Expr>) -> Result<Expr, Simple<String>> {
        if let ExprKind::Access(composite, name) = expr.kind {
            let composite_expr = self.desugar_expr(*composite)?;

            let composite = match composite_expr.clone().ty {
                Type::CompositeInstance(composite) => composite,
                _ => unreachable!(),
            };

            if let Some(method) = composite.methods.iter().find(|m| m.0 == name) {
                let mut args = args
                    .iter()
                    .map(|v| self.desugar_expr(v.clone()).unwrap())
                    .collect::<Vec<Expr>>();
                args.insert(0, composite_expr);
                Ok(Expr {
                    ty: expr.ty.clone(),
                    kind: ExprKind::Call(
                        Box::new(Expr {
                            kind: ExprKind::Variable(Symbol::intern(&format!(
                                "{}_{}",
                                composite.name.as_str(),
                                name.as_str()
                            ))),
                            ty: Type::Function(method.1.clone()),
                        }),
                        args,
                    ),
                })
            } else {
                unreachable!()
            }
        } else {
            Ok(Expr {
                ty: expr.ty.clone(),
                kind: ExprKind::Call(
                    Box::new(self.desugar_expr(expr)?),
                    args.iter()
                        .map(|v| self.desugar_expr(v.clone()).unwrap())
                        .collect::<Vec<Expr>>(),
                ),
            })
        }
    }

    fn desugar_struct(
        &mut self,
        struct_stmt: Rc<RefCell<CompositeType>>,
    ) -> Result<Vec<Stmt>, Simple<String>> {
        let struct_stmt = struct_stmt.borrow();
        let struct_name = struct_stmt.name;
        let mut new_stmts = Vec::new();
        let mut new_body = Vec::new();

        for body in &struct_stmt.body {
            match body {
                Stmt::Type(_) => {}
                Stmt::VarDecl(..) => new_body.push(body.clone()),
                Stmt::Fn(method) => {
                    let mut method_borrow = method.borrow_mut();
                    let method_name = format!(
                        "{}_{}",
                        struct_name.as_str(),
                        method_borrow.prototype.name.as_str()
                    );
                    method_borrow.prototype.name = Symbol::intern(&method_name);
                    new_stmts.push(Stmt::Fn(method.clone()));
                }
                _ => unreachable!(),
            }
        }

        let struct_stmt_without_methods = CompositeType {
            name: struct_name,
            body: new_body,
        };

        self.composites
            .insert(struct_name, struct_stmt_without_methods);

        Ok(new_stmts)
    }
}
