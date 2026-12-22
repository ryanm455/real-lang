use std::collections::HashMap;

use errors::{FileId, Located, SemanticError, SimpleSpan};
use symbols::interner::Symbol;
use syntax::ast::{
    BinOp, Expr, ExprKind, Literal, Stmt, StmtKind, UncompiledCompositeType,
};
use syntax::ty::{BuiltinType, Type, TypeKind};
use syntax::type_provider::TypeStorage;
use syntax::visit::{TryAstMut, try_walk_expr_mut};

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
    composites: HashMap<Symbol, Vec<(Symbol, Option<Expr>)>>,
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
                let fields = def
                    .body
                    .iter()
                    .filter_map(|member| match &member.kind {
                        StmtKind::VarDecl(name, _, _, default) => Some((*name, default.clone())),
                        _ => None,
                    })
                    .collect();
                self.composites.insert(def.name, fields);
            }
        }
    }

    pub fn desugar(&mut self, ast: &mut Vec<Stmt>) -> Result<(), Located<SemanticError>> {
        let mut new_ast = Vec::new();
        // A specialization can be emitted after its first use.
        self.register_structs(ast.iter());
        for stmt in ast.drain(..) {
            self.desugar_stmt(stmt, &mut new_ast)?;
        }
        *ast = new_ast;
        Ok(())
    }

    fn desugar_cond(&mut self, cond: &mut Expr) -> Result<(), Located<SemanticError>> {
        let span = cond.span;
        let ty = Type::new(self.type_store.add(TypeKind::Builtin(BuiltinType::Bool)), span);
        let inner = std::mem::replace(cond, Expr::new(ExprKind::Literal(Literal::Nil), ty, span));
        *cond = Expr::new(
            ExprKind::Access(Box::new(inner), Symbol::intern("value")),
            ty,
            span,
        );
        self.visit_expr(cond)
    }

    fn desugar_stmt(
        &mut self,
        mut stmt: Stmt,
        out: &mut Vec<Stmt>,
    ) -> Result<(), Located<SemanticError>> {
        match &mut stmt.kind {
            StmtKind::Struct(struct_stmt) => {
                let methods = self.desugar_struct(struct_stmt)?;
                out.extend(methods);
                return Ok(());
            }
            StmtKind::Type(..) | StmtKind::Protocol(..) => return Ok(()),
            StmtKind::ExternBlock(block) => {
                out.extend(std::mem::take(block));
                return Ok(());
            }
            StmtKind::If { cond, body, r#else } => {
                self.desugar_cond(cond)?;
                self.desugar(body)?;
                self.desugar(r#else)?;
            }
            StmtKind::Return(expr) => {
                if let Some(e) = expr {
                    self.visit_expr(e)?;
                }
                // Preserve side effects of a Nil call without returning a machine value.
                if expr
                    .as_ref()
                    .is_some_and(|e| matches!(e.ty.get_kind(&self.type_store), TypeKind::Nil))
                {
                    out.push(Stmt::new(StmtKind::Expr(expr.take().unwrap()), stmt.span));
                }
            }
            StmtKind::While(cond, body) => {
                self.desugar_cond(cond)?;
                self.desugar(body)?;
            }
            StmtKind::For {
                init,
                cond,
                inc,
                body,
            } => {
                let mut inits = Vec::new();
                let prev = std::mem::replace(init.as_mut(), Stmt::new(StmtKind::Break, stmt.span));
                self.desugar_stmt(prev, &mut inits)?;
                **init = inits.into_iter().next().unwrap();
                self.desugar_cond(cond)?;
                self.visit_expr(inc)?;
                self.desugar(body)?;
            }
            StmtKind::VarDecl(_, _, _, value) => {
                if let Some(e) = value {
                    self.visit_expr(e)?;
                }
            }
            StmtKind::Expr(expr) => self.visit_expr(expr)?,
            StmtKind::Fn(f) => self.desugar(&mut f.borrow_mut().body)?,
            StmtKind::Break | StmtKind::Continue | StmtKind::Prototype(..) => {}
            StmtKind::GlobalDecl(_) => unreachable!(),
        }
        out.push(stmt);
        Ok(())
    }

    fn desugar_struct_instantiation(
        &mut self,
        struct_name: Symbol,
        fields: Vec<(Symbol, Expr)>,
        ty: Type,
        span: SimpleSpan,
    ) -> Result<Expr, Located<SemanticError>> {
        let field_info = self
            .composites
            .get(&struct_name)
            .cloned()
            .ok_or_else(|| {
                Located::new(
                    SemanticError::StructNotFound {
                        name: struct_name.to_string(),
                    },
                    span,
                )
            })?;

        let desugared_fields = field_info
            .into_iter()
            .map(|(name, default_expr)| {
                let mut field_expr = fields
                    .iter()
                    .find(|(field_name, _)| *field_name == name)
                    .map(|(_, expr)| expr.clone())
                    .or(default_expr)
                    .ok_or_else(|| {
                        Located::new(
                            SemanticError::InvalidStructBody {
                                message: format!("Missing initializer for field {name}"),
                            },
                            span,
                        )
                    })?;
                self.visit_expr(&mut field_expr)?;
                Ok((name, field_expr))
            })
            .collect::<Result<Vec<_>, Located<SemanticError>>>()?;

        Ok(Expr::new(ExprKind::Record(desugared_fields), ty, span))
    }

    fn desugar_struct(
        &mut self,
        struct_stmt: &UncompiledCompositeType,
    ) -> Result<Vec<Stmt>, Located<SemanticError>> {
        let struct_name = struct_stmt.name;
        let mut methods = Vec::new();
        let mut fields = Vec::new();

        for body in &struct_stmt.body {
            match &body.kind {
                StmtKind::Type(..) => {}
                StmtKind::VarDecl(name, _, _, default) => {
                    let mut default = default.clone();
                    if let Some(expr) = &mut default {
                        self.visit_expr(expr)?;
                    }
                    fields.push((*name, default));
                }
                StmtKind::Fn(method) => {
                    let method_name = format!(
                        "{}_{}",
                        struct_name.as_str(),
                        method.borrow().prototype.name.as_str()
                    );
                    method.borrow_mut().prototype.name = Symbol::intern(&method_name);
                    methods.push(Stmt::new(StmtKind::Fn(method.clone()), body.span));
                }
                _ => {
                    return Err(Located::new(
                        SemanticError::InvalidStructBody {
                            message: "Only type declarations, variable declarations, and functions are allowed in struct bodies".to_string(),
                        },
                        SimpleSpan::dummy(self.file_id),
                    ));
                }
            }
        }

        self.composites.insert(struct_name, fields);
        self.desugar(&mut methods)?;
        Ok(methods)
    }
}

impl TryAstMut for Desugarer {
    type Error = Located<SemanticError>;

    fn visit_stmt(&mut self, stmt: &mut Stmt) -> Result<(), Self::Error> {
        let mut out = Vec::new();
        let owned = std::mem::replace(stmt, Stmt::new(StmtKind::Break, stmt.span));
        self.desugar_stmt(owned, &mut out)?;
        if let Some(first) = out.into_iter().next() {
            *stmt = first;
        }
        Ok(())
    }

    fn visit_expr(&mut self, expr: &mut Expr) -> Result<(), Self::Error> {
        let span = expr.span;
        let ty = expr.ty;
        match &mut expr.kind {
            ExprKind::Temporary(..)
            | ExprKind::Copy(_)
            | ExprKind::Sequence(..)
            | ExprKind::ClosureValue { .. }
            | ExprKind::DropClosure(_) => {
                unreachable!("lowering-only node before desugaring")
            }
            ExprKind::StructInstantiation(inst) => {
                let name = inst.name;
                let fields = std::mem::take(&mut inst.fields);
                *expr = self.desugar_struct_instantiation(name, fields, ty, span)?;
            }
            ExprKind::BinOp(op) => {
                if !matches!(op.op, BinOp::Assign | BinOp::And | BinOp::Or) {
                    return Err(crate::invalid(span, "Unresolved binary operator"));
                }
                try_walk_expr_mut(self, expr)?;
            }
            ExprKind::Call(call) => {
                self.visit_expr(&mut call.callee)?;
                let fn_ty = call
                    .callee
                    .ty
                    .get_kind(&self.type_store)
                    .signature(call.callee.span)
                    .ok_or_else(|| {
                        Located::new(
                            SemanticError::InvalidCallExpression {
                                message: format!("LHS is not callable saw type: {}", call.callee.ty),
                            },
                            call.callee.span,
                        )
                    })?;
                for arg in &mut call.args {
                    self.visit_expr(arg)?;
                }
                call.generic_args = None;
                if let Some(parent) = &fn_ty.parent {
                    let call_name = Symbol::intern(&format!(
                        "{}_{}",
                        parent.borrow().name.as_str(),
                        fn_ty.name.as_str(),
                    ));
                    let callee_ty = call.callee.ty;
                    let prev_callee = std::mem::replace(
                        call.callee.as_mut(),
                        Expr::new(ExprKind::Variable(call_name), callee_ty, span),
                    );
                    if !fn_ty.is_static {
                        let ExprKind::Access(stuff, _) = prev_callee.kind else {
                            unreachable!()
                        };
                        call.args.insert(0, *stuff);
                    }
                }
            }
            ExprKind::Ternary { cond, then, r#else } => {
                self.desugar_cond(cond)?;
                self.visit_expr(then)?;
                self.visit_expr(r#else)?;
            }
            ExprKind::Coercion { .. } => {
                let ExprKind::Coercion {
                    expr: mut inner,
                    ty: target,
                } = std::mem::replace(&mut expr.kind, ExprKind::Literal(Literal::Nil))
                else {
                    unreachable!()
                };
                self.visit_expr(&mut inner)?;
                // A literal conversion invokes the protocol initializer.
                if !matches!(target.get_kind(&self.type_store), TypeKind::CompositeInstance(_)) {
                    return Err(crate::invalid(inner.span, "Invalid literal target"));
                }
                *expr = crate::call_unary_method(
                    &mut self.type_store,
                    target,
                    *inner,
                    "init",
                    Some(target),
                    |struct_name, span| {
                        Located::new(
                            SemanticError::MethodNotFound {
                                struct_name: struct_name.to_string(),
                                method_name: "init".into(),
                            },
                            span,
                        )
                    },
                )?;
            }
            ExprKind::Closure(f) => self.desugar(&mut f.borrow_mut().body)?,
            _ => try_walk_expr_mut(self, expr)?,
        }
        Ok(())
    }
}
