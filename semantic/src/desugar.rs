use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use errors::{FileId, Located, SemanticError, SimpleSpan};
use symbols::interner::Symbol;
use symbols::table::SymbolTable;
use syntax::ast::{
    self, BinOpExpr, CallExpr, Expr, ExprKind, Literal, Stmt, StmtKind, StructInstantiationExpr,
    UncompiledCompositeType,
};
use syntax::ty::{BuiltinType, CompositeType, FunctionType, LiteralType, Type, TypeKind};
use syntax::type_provider::TypeStorage;

use crate::liveness::DropMap;

pub fn desugar(
    ast: &mut Vec<Stmt>,
    file_id: FileId,
    type_store: TypeStorage,
    drop_map: &DropMap,
) -> Result<TypeStorage, Located<SemanticError>> {
    let mut desugarer = Desugarer::new(file_id, type_store, drop_map);
    desugarer.desugar(ast)?;
    Ok(desugarer.type_store)
}

pub struct Desugarer<'a> {
    composites: HashMap<Symbol, UncompiledCompositeType>,
    file_id: FileId,
    type_store: TypeStorage,
    symbol_table: SymbolTable<Type>,
    drop_map: &'a DropMap,
}

impl<'a> Desugarer<'a> {
    pub fn new(file_id: FileId, type_store: TypeStorage, drop_map: &'a DropMap) -> Self {
        Desugarer {
            composites: HashMap::new(),
            file_id,
            type_store,
            symbol_table: SymbolTable::new(),
            drop_map,
        }
    }

    fn create_drop_call_in_ast(
        &mut self,
        composite: &Rc<RefCell<CompositeType>>,
        callee: &Expr,
    ) -> Vec<Expr> {
        if composite
            .borrow()
            .conformances
            .iter()
            .map(|c| c.borrow().name)
            .find(|c| c.as_str() == Symbol::intern("Drop").as_str())
            .is_some()
        {
            let drop_method: Option<Rc<FunctionType>> = composite
                .borrow()
                .methods
                .iter()
                .filter(|m| m.0.as_str() == Symbol::intern("drop").as_str())
                .map(|m| m.1.clone())
                .into_iter()
                .find(|m| {
                    m.params.len() == 1
                        && *m.return_type.get_kind(&self.type_store) == TypeKind::Nil
                });

            if let Some(drop_method) = drop_method {
                let drop_method_ty = self.type_store.add(TypeKind::Function(drop_method.clone()));
                let access = Expr::new_dummy(
                    ExprKind::Access(Box::new(callee.clone()), Symbol::intern("drop")),
                    Type::new_dummy(drop_method_ty, self.file_id),
                    self.file_id,
                );
                vec![Expr::new_dummy(
                    ExprKind::Call(CallExpr { callee: Box::new(access), args: vec![], generic_args: None }),
                    drop_method.return_type.clone(),
                    self.file_id,
                )]
            } else {
                unreachable!()
            }
        } else {
            // composite does not implement drop method
            vec![]
        }
    }

    fn process_drop_expr(&mut self, callee: &Expr, ty_id: usize) -> Vec<Expr> {
        let ty_kind = self.type_store.get(ty_id).clone();

        match ty_kind {
            TypeKind::Tuple(items) => {
                let mut drops = Vec::new();
                for (idx, item_ty_id) in items.iter().enumerate() {
                    // construct access expression `callee.<idx>`
                    let access_expr = Expr::new_dummy(
                        ExprKind::Access(
                            Box::new(callee.clone()),
                            Symbol::intern(&idx.to_string()),
                        ),
                        Type::new_dummy(*item_ty_id, self.file_id),
                        self.file_id,
                    );

                    // recursively collect drops for the element
                    drops.extend(self.process_drop_expr(&access_expr, *item_ty_id));
                }
                drops
            }

            TypeKind::Array(elem_ty_id) => {
                // Conservative approach: call drop on the whole array.
                // If you want element-wise drops, you need length info and iteration semantics.
                if let TypeKind::CompositeInstance(_) = self.type_store.get(elem_ty_id) {
                    // create a single drop call on the array itself (common choice)
                    if let TypeKind::CompositeInstance(_) = self.type_store.get(ty_id) {
                        self.create_drop_call_in_ast(
                            &match self.type_store.get(ty_id) {
                                TypeKind::CompositeInstance(ci) => ci.clone(),
                                _ => unreachable!(),
                            },
                            callee,
                        )
                    } else {
                        vec![]
                    }
                } else {
                    vec![]
                }
            }

            TypeKind::CompositeInstance(_) => {
                // Call the composite's drop method on `callee`
                self.create_drop_call_in_ast(
                    &match self.type_store.get(ty_id) {
                        TypeKind::CompositeInstance(ci) => ci.clone(),
                        _ => unreachable!(),
                    },
                    callee,
                )
            }

            _ => vec![],
        }
    }

    pub fn desugar(&mut self, ast: &mut Vec<Stmt>) -> Result<(), Located<SemanticError>> {
        self.symbol_table.enter_scope();
        let mut new_ast = Vec::new();
        // A specialization can be emitted after its first use.
        for stmt in ast.iter() {
            if let StmtKind::Struct(def) = &stmt.kind {
                self.composites.insert(def.name, def.clone());
            }
        }
        for stmt in ast.drain(..) {
            let desugared_stmts = self.desugar_stmt(stmt)?;
            new_ast.extend(desugared_stmts);
        }
        *ast = new_ast;
        self.symbol_table.exit_scope();
        Ok(())
    }

    fn desugar_stmt(&mut self, stmt: Stmt) -> Result<Vec<Stmt>, Located<SemanticError>> {
        let mut stmts = Vec::new();
        if let Some(vars_to_drop) = self.drop_map.get(&stmt.span) {
            for (var, idx) in vars_to_drop {
                println!("Looking up {:?} binding index {} in symbol table", var, idx);

                if let Some(ty) = self.symbol_table.lookup_by_index(var, *idx) {
                    // build an Expr representing the variable itself (by symbol)
                    let var_expr = Expr::new_dummy(
                        ExprKind::Variable(*var),
                        Type::new_dummy(ty.get_id(), self.file_id),
                        self.file_id,
                    );

                    let drop_exprs = self.process_drop_expr(&var_expr, ty.get_id());
                    for drop_expr in drop_exprs {
                        println!("adding drop expr: {}", drop_expr);
                        let drop_expr = self.desugar_expr(drop_expr)?;
                        stmts.push(Stmt::new_dummy(StmtKind::Expr(drop_expr), self.file_id));
                    }
                } else {
                    // helpful debug - symbol lookup failed
                    println!(
                        "warning: asked to drop symbol {:?} binding index {} but it wasn't found in desugarer symbol table",
                        var, idx
                    );
                }
            }
        }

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
            StmtKind::ExternBlock(block) => stmts.extend(self.desugar_extern_block(block)?),
            StmtKind::Else(mut vec) => {
                self.desugar(&mut vec)?;
                stmts.push(Stmt {
                    kind: StmtKind::Else(vec),
                    span: stmt.span,
                });
            }
            StmtKind::Return(expr) => stmts.push(Stmt {
                kind: StmtKind::Return(expr.map(|e| self.desugar_expr(e)).transpose()?),
                span: stmt.span,
            }),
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
                self.symbol_table.add_symbol(o, t.clone());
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
                op: ast::BinOp::Assign,
                rhs,
            }) => {
                let lhs = self.desugar_expr(*lhs)?;
                let rhs = self.desugar_expr(*rhs)?;

                Ok(Expr {
                    kind: ExprKind::BinOp(BinOpExpr {
                        lhs: Box::new(lhs),
                        op: ast::BinOp::Assign,
                        rhs: Box::new(rhs),
                    }),
                    ty: expr.ty,
                    span: expr.span,
                })
            }
            ExprKind::BinOp(op_expr) => {
                let lhs = self.desugar_expr(*op_expr.lhs)?;
                let rhs = self.desugar_expr(*op_expr.rhs)?;

                let method_name = match op_expr.op {
                    ast::BinOp::Add => Symbol::intern("+"),
                    ast::BinOp::Sub => Symbol::intern("-"),
                    ast::BinOp::Mul => Symbol::intern("*"),
                    ast::BinOp::Div => Symbol::intern("/"),
                    ast::BinOp::Mod => Symbol::intern("%"),
                    ast::BinOp::Ne => Symbol::intern("!="),
                    ast::BinOp::Gt => Symbol::intern("<"),
                    ast::BinOp::Lt => Symbol::intern(">"),
                    ast::BinOp::Ge => Symbol::intern("<="),
                    ast::BinOp::Le => Symbol::intern(">="),
                    ast::BinOp::And => Symbol::intern("&&"),
                    ast::BinOp::Or => Symbol::intern("||"),
                    ast::BinOp::Assign
                    | ast::BinOp::AddAssign
                    | ast::BinOp::SubAssign
                    | ast::BinOp::MulAssign
                    | ast::BinOp::DivAssign => {
                        return Err(Located::new(
                            SemanticError::InvalidAssignmentOperation {
                                message: format!(
                                    "Assignment operator {} not yet desugared",
                                    op_expr.op
                                ),
                            },
                            SimpleSpan::new(0, 0, self.file_id),
                        ));
                    }
                    ast::BinOp::Eq => unreachable!(),
                };

                let method_owner_type = self.type_store.get(lhs.ty.get_id());

                let method_ty = if let TypeKind::CompositeInstance(inst) = method_owner_type {
                    if let Some(m) = inst
                        .borrow()
                        .methods
                        .iter()
                        .filter(|m| m.0 == method_name)
                        .map(|m| m.1.clone())
                        .find(|m| m.params.len() == 2)
                    {
                        m.clone()
                    } else {
                        return Err(Located::new(
                            SemanticError::MethodNotFound {
                                struct_name: inst.borrow().name.to_string(),
                                method_name: method_name.to_string(),
                            },
                            lhs.span,
                        ));
                    }
                } else {
                    return Err(Located::new(
                        SemanticError::InvalidOperation {
                            message: format!(
                                "Cannot call method on non-composite type `{}`. This may be an analysis ordering issue.",
                                method_owner_type
                            ),
                        },
                        lhs.span,
                    ));
                };

                // Create a call expression: lhs.method_name(rhs)
                let call_expr = Expr {
                    kind: ExprKind::Call(CallExpr {
                        callee: Box::new(Expr {
                            kind: ExprKind::Access(Box::new(lhs), method_name),
                            ty: Type::new(
                                self.type_store.add(TypeKind::Function(method_ty.clone())),
                                expr.span,
                            ),
                            span: expr.span,
                        }),
                        args: vec![rhs],
                        generic_args: None,
                    }),
                    ty: method_ty.return_type.clone(),
                    span: expr.span,
                };
                self.desugar_expr(call_expr)
            }
            ExprKind::Call(call_expr) => {
                let callee = self.desugar_expr(*call_expr.callee)?;

                let fn_ty = match self.type_store.get(callee.ty.get_id()) {
                    TypeKind::Function(fn_ty) => Ok(fn_ty.clone()),
                    _ => Err(Located::new(
                        SemanticError::InvalidCallExpression {
                            message: format!("LHS is not callable saw type: {}", callee.ty),
                        },
                        callee.span,
                    )),
                }?;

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
                        ty: fn_ty.return_type.clone(),
                        kind: ExprKind::Call(CallExpr {
                            callee: Box::new(Expr {
                                kind: ExprKind::Variable(call_name),
                                ty: callee.ty.clone(),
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
                        ty: fn_ty.return_type.clone(),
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
                let cond = self.desugar_expr(*cond)?;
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
            ExprKind::Literal(_) | ExprKind::Variable(_) => Ok(expr),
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

    fn desugar_extern_block(
        &mut self,
        block: Vec<Stmt>,
    ) -> Result<Vec<Stmt>, Located<SemanticError>> {
        for b in block.iter() {
            match &b.kind {
                StmtKind::Prototype(p) => {
                    p.borrow_mut().is_extern = true;
                }
                _ => {
                    return Err(Located::new(
                        SemanticError::InvalidExternBlock {
                            message: "Only prototypes are allowed in extern blocks".to_string(),
                        },
                        SimpleSpan::new(0, 0, self.file_id),
                    ));
                }
            }
        }

        Ok(block)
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
                        Some((name.clone(), default_expr.clone()))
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

                let field_expr = field_expr.ok_or_else(|| Located::new(
                    SemanticError::InvalidStructBody {
                        message: format!("Missing initializer for field {name}"),
                    },
                    span,
                ))?;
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
            name: struct_name,
            body: new_body,
            conformances: vec![],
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

    /// Checks if an expression is a literal that needs to be wrapped in a
    /// standard library struct (e.g., `5` -> `Int(value: 5)`), conforming to a target type.
    /// If it does, it returns a new `StructInstantiation` expression.
    /// Otherwise, it returns the original expression.
    fn perform_coercion(
        &mut self,
        expr: Expr,
        target_ty: &Type,
    ) -> Result<Expr, Located<SemanticError>> {
        // First, check if the target type is a composite type we can wrap into.
        let target_composite =
            if let TypeKind::CompositeInstance(ci) = self.type_store.get(target_ty.get_id()) {
                ci
            } else {
                // Target is not a struct, no wrapping needed.
                return Ok(expr);
            };

        // Next, check if the expression's type is a Builtin type that can be wrapped.
        let target_name = match self.type_store.get(expr.ty.get_id()) {
            TypeKind::Builtin(builtin_ty) => {
                let target_name = target_composite.borrow().name;
                let is_compatible = match builtin_ty {
                    BuiltinType::Int(_) => target_name == Symbol::intern("Int"),
                    BuiltinType::Float(_) => target_name == Symbol::intern("Float"),
                    BuiltinType::Bool => target_name == Symbol::intern("Bool"),
                    _ => false,
                };

                is_compatible.then(|| target_name)
            }
            TypeKind::UnresolvedLiteral(LiteralType::Int) => {
                let target_name = target_composite.borrow().name;
                let is_compatible = [
                    Symbol::intern("Int"),
                    Symbol::intern("Int32"),
                    Symbol::intern("Int64"),
                ]
                .contains(&target_name);

                is_compatible.then(|| target_name)
            }
            TypeKind::UnresolvedLiteral(LiteralType::Float) => {
                let target_name = target_composite.borrow().name;
                let is_compatible = [Symbol::intern("Float")].contains(&target_name);

                is_compatible.then(|| target_name)
            }
            _ => None,
        };

        if let Some(target_name) = target_name {
            let expr_span = expr.span;

            // This is a literal that is compatible with the target type and needs to be wrapped.
            let new_expr = Expr {
                kind: ExprKind::StructInstantiation(StructInstantiationExpr {
                    name: target_name,
                    // We assume the constructor takes a single argument named "value".
                    // This is a convention the standard library must follow.
                    fields: vec![(Symbol::intern("value"), expr)],
                    generic_args: None,
                }),
                // The type of this new expression is the target struct type itself.
                ty: target_ty.clone(),
                span: expr_span,
            };
            // Recursively desugar the new expression.
            return self.desugar_expr(new_expr);
        }

        dbg!("Did not wrap a value that was supposed to be wrapped.");

        Ok(expr)
    }
}
