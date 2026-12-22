use std::convert::Infallible;

use crate::ast::{Expr, ExprKind, Stmt, StmtKind};

pub trait AstVisit {
    fn visit_stmt(&mut self, stmt: &Stmt) {
        walk_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &Expr) {
        walk_expr(self, expr);
    }
}

pub trait TryAstMut {
    type Error;

    fn visit_stmt(&mut self, stmt: &mut Stmt) -> Result<(), Self::Error> {
        try_walk_stmt_mut(self, stmt)
    }

    fn visit_expr(&mut self, expr: &mut Expr) -> Result<(), Self::Error> {
        try_walk_expr_mut(self, expr)
    }
}

pub trait AstMut {
    fn visit_stmt(&mut self, stmt: &mut Stmt) {
        walk_stmt_mut(self, stmt);
    }

    fn visit_expr(&mut self, expr: &mut Expr) {
        walk_expr_mut(self, expr);
    }
}

macro_rules! define_walkers {
    (
        $walk_stmt:ident, $walk_expr:ident,
        $trait:ident,
        $ret:ty,
        $ok:expr,
        ($($mut:tt)*),
        ($($q:tt)*)
    ) => {
        pub fn $walk_stmt<V: $trait + ?Sized>(v: &mut V, stmt: &$($mut)* Stmt) -> $ret {
            match &$($mut)* stmt.kind {
                StmtKind::Block(body) => {
                    for s in body {
                        v.visit_stmt(s)$($q)*;
                    }
                }
                StmtKind::If { cond, body, r#else } => {
                    v.visit_expr(cond)$($q)*;
                    for s in body {
                        v.visit_stmt(s)$($q)*;
                    }
                    for s in r#else {
                        v.visit_stmt(s)$($q)*;
                    }
                }
                StmtKind::Return(value) => {
                    if let Some(expr) = value {
                        v.visit_expr(expr)$($q)*;
                    }
                }
                StmtKind::While(cond, body) => {
                    v.visit_expr(cond)$($q)*;
                    for s in body {
                        v.visit_stmt(s)$($q)*;
                    }
                }
                StmtKind::For {
                    init,
                    cond,
                    inc,
                    body,
                } => {
                    v.visit_stmt(init)$($q)*;
                    v.visit_expr(cond)$($q)*;
                    v.visit_expr(inc)$($q)*;
                    for s in body {
                        v.visit_stmt(s)$($q)*;
                    }
                }
                StmtKind::VarDecl(_, _, _, value) => {
                    if let Some(expr) = value {
                        v.visit_expr(expr)$($q)*;
                    }
                }
                StmtKind::Expr(expr) => {
                    v.visit_expr(expr)$($q)*;
                }
                StmtKind::Fn(func) => {
                    for s in &$($mut)* func.body {
                        v.visit_stmt(s)$($q)*;
                    }
                }
                StmtKind::Struct(def) => {
                    for s in &$($mut)* def.body {
                        v.visit_stmt(s)$($q)*;
                    }
                    for c in &$($mut)* def.conditional {
                        for s in &$($mut)* c.methods {
                            v.visit_stmt(s)$($q)*;
                        }
                    }
                }
                StmtKind::Break
                | StmtKind::Continue
                | StmtKind::Prototype(_)
                | StmtKind::Protocol(_)
                | StmtKind::Type(..)
                | StmtKind::GlobalDecl(_) => {}
            }
            $ok
        }

        pub fn $walk_expr<V: $trait + ?Sized>(v: &mut V, expr: &$($mut)* Expr) -> $ret {
            match &$($mut)* expr.kind {
                ExprKind::Copy(inner)
                | ExprKind::DropClosure(inner)
                | ExprKind::Access(inner, _)
                | ExprKind::Coercion { expr: inner, .. } => {
                    v.visit_expr(inner)$($q)*;
                }
                ExprKind::Sequence(effects, value) => {
                    for e in effects {
                        v.visit_expr(e)$($q)*;
                    }
                    v.visit_expr(value)$($q)*;
                }
                ExprKind::Temporary(value, _, cleanup) => {
                    v.visit_expr(value)$($q)*;
                    for e in cleanup {
                        v.visit_expr(e)$($q)*;
                    }
                }
                ExprKind::Closure(func) => {
                    for s in &$($mut)* func.body {
                        v.visit_stmt(s)$($q)*;
                    }
                }
                ExprKind::ClosureValue { captures, .. }
                | ExprKind::Array(captures)
                | ExprKind::Tuple(captures) => {
                    for e in captures {
                        v.visit_expr(e)$($q)*;
                    }
                }
                ExprKind::UnaryOp(op) => {
                    v.visit_expr(&$($mut)* op.rhs)$($q)*;
                }
                ExprKind::BinOp(op) => {
                    v.visit_expr(&$($mut)* op.lhs)$($q)*;
                    v.visit_expr(&$($mut)* op.rhs)$($q)*;
                }
                ExprKind::Call(call) => {
                    v.visit_expr(&$($mut)* call.callee)$($q)*;
                    for e in &$($mut)* call.args {
                        v.visit_expr(e)$($q)*;
                    }
                }
                ExprKind::Index(obj, idx) => {
                    v.visit_expr(obj)$($q)*;
                    v.visit_expr(idx)$($q)*;
                }
                ExprKind::StructInstantiation(inst) => {
                    for (_, e) in &$($mut)* inst.fields {
                        v.visit_expr(e)$($q)*;
                    }
                }
                ExprKind::Record(fields) => {
                    for (_, e) in fields {
                        v.visit_expr(e)$($q)*;
                    }
                }
                ExprKind::Try { operand, cleanup, .. } => {
                    v.visit_expr(operand)$($q)*;
                    for stmt in cleanup {
                        v.visit_stmt(stmt)$($q)*;
                    }
                }
                ExprKind::Match(m) => {
                    v.visit_expr(&$($mut)* m.subject)$($q)*;
                    for arm in &$($mut)* m.arms {
                        v.visit_expr(&$($mut)* arm.value)$($q)*;
                        for e in &$($mut)* arm.cleanup {
                            v.visit_expr(e)$($q)*;
                        }
                    }
                }
                ExprKind::Ternary { cond, then, r#else } => {
                    v.visit_expr(cond)$($q)*;
                    v.visit_expr(then)$($q)*;
                    v.visit_expr(r#else)$($q)*;
                }
                ExprKind::Literal(_) | ExprKind::Variable(_) | ExprKind::FunctionValue(_) => {}
            }
            $ok
        }
    };
}

define_walkers!(walk_stmt, walk_expr, AstVisit, (), (), (), ());
define_walkers!(
    try_walk_stmt_mut,
    try_walk_expr_mut,
    TryAstMut,
    Result<(), V::Error>,
    Ok(()),
    (mut),
    (?)
);

struct InfallibleAdapter<'a, V: ?Sized>(&'a mut V);

impl<V: AstMut + ?Sized> TryAstMut for InfallibleAdapter<'_, V> {
    type Error = Infallible;

    fn visit_stmt(&mut self, stmt: &mut Stmt) -> Result<(), Infallible> {
        self.0.visit_stmt(stmt);
        Ok(())
    }

    fn visit_expr(&mut self, expr: &mut Expr) -> Result<(), Infallible> {
        self.0.visit_expr(expr);
        Ok(())
    }
}

pub fn walk_stmt_mut<V: AstMut + ?Sized>(v: &mut V, stmt: &mut Stmt) {
    let _ = try_walk_stmt_mut(&mut InfallibleAdapter(v), stmt);
}

pub fn walk_expr_mut<V: AstMut + ?Sized>(v: &mut V, expr: &mut Expr) {
    let _ = try_walk_expr_mut(&mut InfallibleAdapter(v), expr);
}
