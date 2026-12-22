use std::collections::HashMap;

use errors::{FileId, Located, SemanticError, SimpleSpan};
use symbols::interner::Symbol;
use syntax::ast::{
    self, BinOpExpr, CallExpr, Expr, ExprKind, Stmt, StmtKind, UncompiledCompositeType,
};
use syntax::ty::{BuiltinType, Type, TypeKind};
use syntax::type_provider::TypeStorage;

pub fn desugar(
    ast: &mut Vec<Stmt>,
    file_id: FileId,
    type_store: TypeStorage,
) -> Result<TypeStorage, Located<SemanticError>> {
    let mut desugarer = Desugarer::new(file_id, type_store);
    desugarer.desugar(ast)?;
    Ok(desugarer.type_store)
}

pub struct Desugarer {
    composites: HashMap<Symbol, UncompiledCompositeType>,
    file_id: FileId,
    type_store: TypeStorage,
}

impl Desugarer {
    pub fn new(file_id: FileId, type_store: TypeStorage) -> Self {
        Desugarer {
            composites: HashMap::new(),
            file_id,
            type_store,
        }
    }

    pub(crate) fn into_store(self) -> TypeStorage {
        self.type_store
    }

    pub(crate) fn register_structs<'a>(
        &mut self,
        declarations: impl IntoIterator<Item = &'a Stmt>,
    ) {
        for stmt in declarations {
            if let StmtKind::Struct(def) = &stmt.kind {
                self.composites.insert(def.name, def.clone());
            }
        }
    }

    pub fn desugar(&mut self, ast: &mut Vec<Stmt>) -> Result<(), Located<SemanticError>> {
        let mut new_ast = Vec::new();
        // A specialization can be emitted after its first use.
        self.register_structs(ast.iter());
        for stmt in ast.drain(..) {
            let desugared_stmts = self.desugar_stmt(stmt)?;
            new_ast.extend(desugared_stmts);
        }
        *ast = new_ast;
        Ok(())
    }

    fn desugar_stmt(&mut self, stmt: Stmt) -> Result<Vec<Stmt>, Located<SemanticError>> {
        let mut stmts = Vec::new();
        match stmt.kind {
            StmtKind::Struct(struct_stmt) => stmts.extend(self.desugar_struct(&struct_stmt)?),
            StmtKind::Type(..) => {}
            StmtKind::If {
                cond,
                mut body,
                r#else,
            } => {
                let cond_span = cond.span;
                let cond_ty_kind = self.type_store.add(TypeKind::Builtin(BuiltinType::Bool));
                let cond = self.desugar_expr(Expr {
                    kind: ExprKind::Access(Box::new(cond), Symbol::intern("value")),
                    ty: Type::new(cond_ty_kind, cond_span),
                    span: cond_span,
                })?;

                self.desugar(&mut body)?;
                let r#else = r#else.map(|e| self.desugar_stmt(*e)).transpose()?;

                stmts.push(Stmt {
                    kind: StmtKind::If {
                        cond,
                        body,
                        r#else: r#else.map(|mut v| Box::new(v.remove(0))),
                    },
                    span: stmt.span,
                });
            }
            StmtKind::ExternBlock(block) => stmts.extend(block),
            StmtKind::Else(mut vec) => {
                self.desugar(&mut vec)?;
                stmts.push(Stmt {
                    kind: StmtKind::Else(vec),
                    span: stmt.span,
                });
            }
            StmtKind::Return(expr) => {
                let mut result = expr.map(|e| self.desugar_expr(e)).transpose()?;
                // Preserve side effects of a Nil call without returning a machine value.
                if result
                    .as_ref()
                    .is_some_and(|e| matches!(e.ty.get_kind(&self.type_store), TypeKind::Nil))
                {
                    stmts.push(Stmt::new(StmtKind::Expr(result.take().unwrap()), stmt.span));
                }
                stmts.push(Stmt::new(StmtKind::Return(result), stmt.span));
            }
            StmtKind::While(cond, mut vec) => {
                let cond_span = cond.span;
                let cond_ty_kind = self.type_store.add(TypeKind::Builtin(BuiltinType::Bool));
                let cond = self.desugar_expr(Expr {
                    kind: ExprKind::Access(Box::new(cond), Symbol::intern("value")),
                    ty: Type::new(cond_ty_kind, cond_span),
                    span: cond_span,
                })?;

                self.desugar(&mut vec)?;
                stmts.push(Stmt {
                    kind: StmtKind::While(cond, vec),
                    span: stmt.span,
                });
            }
            StmtKind::For {
                init,
                cond,
                inc,
                mut body,
            } => {
                let cond_span = cond.span;
                let cond_ty_kind = self.type_store.add(TypeKind::Builtin(BuiltinType::Bool));
                let cond = self.desugar_expr(Expr {
                    kind: ExprKind::Access(Box::new(cond), Symbol::intern("value")),
                    ty: Type::new(cond_ty_kind, cond_span),
                    span: cond_span,
                })?;

                stmts.push(Stmt {
                    kind: StmtKind::For {
                        init: Box::new(self.desugar_stmt(*init)?.into_iter().next().unwrap()),
                        cond,
                        inc: self.desugar_expr(inc)?,
                        body: {
                            self.desugar(&mut body)?;
                            body
                        },
                    },
                    span: stmt.span,
                });
            }
            StmtKind::VarDecl(o, m, t, e) => {
                stmts.push(Stmt {
                    kind: StmtKind::VarDecl(o, m, t, e.map(|e| self.desugar_expr(e)).transpose()?),
                    span: stmt.span,
                });
            }
            StmtKind::Expr(expr) => stmts.push(Stmt {
                kind: (StmtKind::Expr(self.desugar_expr(expr)?)),
                span: stmt.span,
            }),
            StmtKind::Fn(ref f) => {
                let mut borrowed = f.borrow_mut();
                self.desugar(&mut borrowed.body)?;
                stmts.push(Stmt {
                    kind: StmtKind::Fn(f.clone()),
                    span: stmt.span,
                });
            }
            StmtKind::Break | StmtKind::Continue | StmtKind::Prototype(..) => stmts.push(stmt),
            StmtKind::Protocol(..) => {}
            StmtKind::GlobalDecl(_) => unreachable!(),
        }
        Ok(stmts)
    }

    fn desugar_expr(&mut self, expr: Expr) -> Result<Expr, Located<SemanticError>> {
        match expr.kind {
            ExprKind::Match(m) => Ok(Expr {
                kind: ExprKind::Match(m.map_exprs(|e| self.desugar_expr(e))?),
                ..expr
            }),
            ExprKind::Temporary(..) | ExprKind::Copy(_) | ExprKind::Sequence(..) => {
                unreachable!("ownership lowering runs after desugaring")
            }
            ExprKind::StructInstantiation(struct_inst_expr) => self.desugar_struct_instantiation(
                struct_inst_expr.name,
                struct_inst_expr.fields,
                expr.ty,
                expr.span,
            ),
            ExprKind::Array(vec) => Ok(Expr {
                kind: ExprKind::Array(
                    vec.into_iter()
                        .map(|v| self.desugar_expr(v))
                        .collect::<Result<Vec<_>, _>>()?,
                ),
                ty: expr.ty,
                span: expr.span,
            }),
            ExprKind::UnaryOp(mut op) => {
                op.rhs = Box::new(self.desugar_expr(*op.rhs)?);
                Ok(Expr {
                    kind: ExprKind::UnaryOp(op),
                    ty: expr.ty,
                    span: expr.span,
                })
            }
            ExprKind::BinOp(BinOpExpr {
                lhs,
                op: op @ (ast::BinOp::Assign | ast::BinOp::And | ast::BinOp::Or),
                rhs,
            }) => {
                let lhs = self.desugar_expr(*lhs)?;
                let rhs = self.desugar_expr(*rhs)?;

                Ok(Expr {
                    kind: ExprKind::BinOp(BinOpExpr {
                        lhs: Box::new(lhs),
                        op,
                        rhs: Box::new(rhs),
                    }),
                    ty: expr.ty,
                    span: expr.span,
                })
            }
            ExprKind::BinOp(_) => Err(Located::new(
                SemanticError::InvalidOperation {
                    message: "Unresolved binary operator".into(),
                },
                expr.span,
            )),
            ExprKind::Call(call_expr) => {
                let callee = self.desugar_expr(*call_expr.callee)?;

                let fn_ty = callee
                    .ty
                    .get_kind(&self.type_store)
                    .signature(callee.span)
                    .ok_or_else(|| {
                        Located::new(
                            SemanticError::InvalidCallExpression {
                                message: format!("LHS is not callable saw type: {}", callee.ty),
                            },
                            callee.span,
                        )
                    })?;

                let mut args = call_expr
                    .args
                    .into_iter()
                    .map(|v| self.desugar_expr(v))
                    .collect::<Result<Vec<_>, _>>()?;

                if let Some(parent) = &fn_ty.parent {
                    let call_name = Symbol::intern(&format!(
                        "{}_{}",
                        parent.borrow().name.as_str(),
                        fn_ty.name.as_str(),
                    ));

                    if !fn_ty.is_static {
                        // (stuff).test(...)
                        // Int.test(stuff, ...)
                        let stuff = if let Expr {
                            kind: ExprKind::Access(stuff, _),
                            ..
                        } = callee
                        {
                            stuff
                        } else {
                            unreachable!()
                        };

                        args.insert(0, *stuff);
                    }

                    Ok(Expr {
                        ty: expr.ty,
                        kind: ExprKind::Call(CallExpr {
                            callee: Box::new(Expr {
                                kind: ExprKind::Variable(call_name),
                                ty: callee.ty,
                                span: expr.span,
                            }),
                            args,
                            generic_args: None,
                        }),
                        span: expr.span,
                    })
                } else {
                    // normal call
                    Ok(Expr {
                        ty: expr.ty,
                        kind: ExprKind::Call(CallExpr {
                            callee: Box::new(callee),
                            args,
                            generic_args: None,
                        }),
                        span: expr.span,
                    })
                }
            }
            ExprKind::Index(lhs, idx) => Ok(Expr {
                kind: ExprKind::Index(
                    Box::new(self.desugar_expr(*lhs)?),
                    Box::new(self.desugar_expr(*idx)?),
                ),
                ty: expr.ty,
                span: expr.span,
            }),
            ExprKind::Ternary { cond, then, r#else } => {
                let cond_span = cond.span;
                let bool_id = self.type_store.add(TypeKind::Builtin(BuiltinType::Bool));
                let cond = self.desugar_expr(Expr::new(
                    ExprKind::Access(cond, Symbol::intern("value")),
                    Type::new(bool_id, cond_span),
                    cond_span,
                ))?;
                let then = self.desugar_expr(*then)?;
                let r#else = self.desugar_expr(*r#else)?;
                Ok(Expr {
                    kind: ExprKind::Ternary {
                        cond: Box::new(cond),
                        then: Box::new(then),
                        r#else: Box::new(r#else),
                    },
                    ty: expr.ty,
                    span: expr.span,
                })
            }
            ExprKind::Record(fields) => {
                let fields = fields
                    .into_iter()
                    .map(|(name, expr)| Ok((name, self.desugar_expr(expr)?)))
                    .collect::<Result<Vec<(Symbol, ast::Expr)>, Located<SemanticError>>>()?;
                Ok(Expr {
                    kind: ExprKind::Record(fields),
                    ty: expr.ty,
                    span: expr.span,
                })
            }
            ExprKind::Coercion {
                expr: inner_expr,
                ty,
            } => {
                let desugared_inner = self.desugar_expr(*inner_expr)?;
                self.perform_coercion(desugared_inner, &ty)
            }
            ExprKind::Access(inner_expr, field) => {
                let inner_expr = self.desugar_expr(*inner_expr)?;
                Ok(Expr {
                    kind: ExprKind::Access(Box::new(inner_expr), field),
                    ty: expr.ty,
                    span: expr.span,
                })
            }
            ExprKind::Closure(f) => {
                let mut fun = f.borrow_mut();
                self.desugar(&mut fun.body)?;
                drop(fun);
                Ok(Expr::new(ExprKind::Closure(f), expr.ty, expr.span))
            }
            ExprKind::ClosureValue { .. } | ExprKind::DropClosure(_) => {
                unreachable!("lowering-only closure node")
            }
            ExprKind::Literal(_) | ExprKind::Variable(_) | ExprKind::FunctionValue(_) => Ok(expr),
            ExprKind::Tuple(exprs) => Ok(Expr {
                kind: ExprKind::Tuple(
                    exprs
                        .iter()
                        .map(|e| self.desugar_expr(e.clone()))
                        .collect::<Result<Vec<_>, _>>()?,
                ),
                ty: expr.ty,
                span: expr.span,
            }),
        }
    }

    fn desugar_struct_instantiation(
        &mut self,
        struct_name: Symbol,
        fields: Vec<(Symbol, Expr)>,
        ty: Type,
        span: SimpleSpan,
    ) -> Result<Expr, Located<SemanticError>> {
        let field_info: Vec<(Symbol, Option<Expr>)> = {
            let composite = self.composites.get(&struct_name).ok_or_else(|| {
                Located::new(
                    SemanticError::StructNotFound {
                        name: struct_name.to_string(),
                    },
                    span,
                )
            })?;
            composite
                .body
                .iter()
                .filter_map(|stmt| {
                    if let StmtKind::VarDecl(name, _, _, default_expr) = &stmt.kind {
                        Some((*name, default_expr.clone()))
                    } else {
                        None
                    }
                })
                .collect()
        };

        let desugared_fields = field_info
            .into_iter()
            .map(|(name, default_expr)| {
                let field_expr = fields
                    .iter()
                    .find(|(field_name, _)| field_name == &name)
                    .map(|(_, expr)| expr.clone())
                    .or(default_expr);

                let field_expr = field_expr.ok_or_else(|| {
                    Located::new(
                        SemanticError::InvalidStructBody {
                            message: format!("Missing initializer for field {name}"),
                        },
                        span,
                    )
                })?;
                let desugared = self.desugar_expr(field_expr)?;
                Ok((name, desugared))
            })
            .collect::<Result<Vec<(Symbol, ast::Expr)>, Located<SemanticError>>>()?;

        Ok(Expr {
            kind: ExprKind::Record(desugared_fields),
            ty,
            span,
        })
    }

    fn desugar_struct(
        &mut self,
        struct_stmt: &UncompiledCompositeType,
    ) -> Result<Vec<Stmt>, Located<SemanticError>> {
        let struct_name = struct_stmt.name;
        let mut new_stmts = Vec::new();
        let mut new_body = Vec::new();

        for body in &struct_stmt.body {
            match &body.kind {
                StmtKind::Type(..) => {}
                StmtKind::VarDecl(..) => new_body.extend(self.desugar_stmt(body.clone())?),
                StmtKind::Fn(method) => {
                    let method_name = format!(
                        "{}_{}",
                        struct_name.as_str(),
                        method.borrow().prototype.name.as_str()
                    );
                    method.borrow_mut().prototype.name = Symbol::intern(&method_name);
                    new_stmts.push(Stmt { kind: StmtKind::Fn(method.clone()), span: body.span });
                }
                _ => return Err(Located::new(SemanticError::InvalidStructBody { message: "Only type declarations, variable declarations, and functions are allowed in struct bodies".to_string() }, SimpleSpan::new(0, 0, self.file_id))),
            }
        }

        let struct_stmt_without_methods = UncompiledCompositeType {
            is_pub: struct_stmt.is_pub,
            cases: struct_stmt.cases.clone(),
            name: struct_name,
            body: new_body,
            conformances: vec![],
            conditional: vec![],
            generic_params: struct_stmt.generic_params.clone(),
        };

        self.composites
            .insert(struct_name, struct_stmt_without_methods);

        new_stmts
            .into_iter()
            .flat_map(|s| match self.desugar_stmt(s) {
                Ok(v) => v.into_iter().map(Ok).collect::<Vec<_>>(),
                Err(e) => vec![Err(e)],
            })
            .collect()
    }

    // A literal conversion invokes the protocol initializer. Its implementation
    // owns the layout and may do more than store the raw value.
    fn perform_coercion(
        &mut self,
        expr: Expr,
        target: &Type,
    ) -> Result<Expr, Located<SemanticError>> {
        let span = expr.span;
        let TypeKind::CompositeInstance(def) = target.get_kind(&self.type_store) else {
            return Err(Located::new(
                SemanticError::InvalidOperation {
                    message: "Invalid literal target".into(),
                },
                span,
            ));
        };
        let def = def.borrow();
        let name = Symbol::intern(&format!("{}_init", def.name));
        let init = def
            .methods
            .iter()
            .find(|(n, f)| n.as_str() == "init" && f.params.len() == 1)
            .map(|(_, f)| f.clone())
            .ok_or_else(|| {
                Located::new(
                    SemanticError::MethodNotFound {
                        struct_name: def.name.to_string(),
                        method_name: "init".into(),
                    },
                    span,
                )
            })?;
        drop(def);
        let ty = Type::new(self.type_store.add(TypeKind::Function(init)), span);
        Ok(Expr {
            kind: ExprKind::Call(CallExpr {
                callee: Box::new(Expr {
                    kind: ExprKind::Variable(name),
                    ty,
                    span,
                }),
                args: vec![expr],
                generic_args: None,
            }),
            ty: *target,
            span,
        })
    }
}
