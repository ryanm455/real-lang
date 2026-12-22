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

pub fn walk_stmt<V: AstVisit + ?Sized>(v: &mut V, stmt: &Stmt) {
    match &stmt.kind {
        StmtKind::If { cond, body, r#else } => {
            v.visit_expr(cond);
            body.iter().for_each(|s| v.visit_stmt(s));
            r#else.iter().for_each(|s| v.visit_stmt(s));
        }
        StmtKind::Return(value) => {
            if let Some(expr) = value {
                v.visit_expr(expr);
            }
        }
        StmtKind::While(cond, body) => {
            v.visit_expr(cond);
            body.iter().for_each(|s| v.visit_stmt(s));
        }
        StmtKind::For {
            init,
            cond,
            inc,
            body,
        } => {
            v.visit_stmt(init);
            v.visit_expr(cond);
            v.visit_expr(inc);
            body.iter().for_each(|s| v.visit_stmt(s));
        }
        StmtKind::VarDecl(_, _, _, value) => {
            if let Some(expr) = value {
                v.visit_expr(expr);
            }
        }
        StmtKind::Expr(expr) => v.visit_expr(expr),
        StmtKind::Fn(func) => func.borrow().body.iter().for_each(|s| v.visit_stmt(s)),
        StmtKind::Struct(def) => {
            def.body.iter().for_each(|s| v.visit_stmt(s));
            for c in &def.conditional {
                c.methods.iter().for_each(|s| v.visit_stmt(s));
            }
        }
        StmtKind::ExternBlock(stmts) => stmts.iter().for_each(|s| v.visit_stmt(s)),
        StmtKind::Break
        | StmtKind::Continue
        | StmtKind::Prototype(_)
        | StmtKind::Protocol(_)
        | StmtKind::Type(..)
        | StmtKind::GlobalDecl(_) => {}
    }
}

pub fn walk_expr<V: AstVisit + ?Sized>(v: &mut V, expr: &Expr) {
    match &expr.kind {
        ExprKind::Copy(inner)
        | ExprKind::DropClosure(inner)
        | ExprKind::Access(inner, _)
        | ExprKind::Coercion { expr: inner, .. } => v.visit_expr(inner),
        ExprKind::Sequence(effects, value) | ExprKind::Temporary(value, _, effects) => {
            if matches!(expr.kind, ExprKind::Temporary(..)) {
                v.visit_expr(value);
                effects.iter().for_each(|e| v.visit_expr(e));
            } else {
                effects.iter().for_each(|e| v.visit_expr(e));
                v.visit_expr(value);
            }
        }
        ExprKind::Closure(func) => func.borrow().body.iter().for_each(|s| v.visit_stmt(s)),
        ExprKind::ClosureValue { captures, .. }
        | ExprKind::Array(captures)
        | ExprKind::Tuple(captures) => captures.iter().for_each(|e| v.visit_expr(e)),
        ExprKind::UnaryOp(op) => v.visit_expr(&op.rhs),
        ExprKind::BinOp(op) => {
            v.visit_expr(&op.lhs);
            v.visit_expr(&op.rhs);
        }
        ExprKind::Call(call) => {
            v.visit_expr(&call.callee);
            call.args.iter().for_each(|e| v.visit_expr(e));
        }
        ExprKind::Index(obj, idx) => {
            v.visit_expr(obj);
            v.visit_expr(idx);
        }
        ExprKind::StructInstantiation(inst) => inst.fields.iter().for_each(|(_, e)| v.visit_expr(e)),
        ExprKind::Record(fields) => fields.iter().for_each(|(_, e)| v.visit_expr(e)),
        ExprKind::Match(m) => {
            v.visit_expr(&m.subject);
            for arm in &m.arms {
                v.visit_expr(&arm.value);
                arm.cleanup.iter().for_each(|e| v.visit_expr(e));
            }
        }
        ExprKind::Ternary { cond, then, r#else } => {
            v.visit_expr(cond);
            v.visit_expr(then);
            v.visit_expr(r#else);
        }
        ExprKind::Literal(_) | ExprKind::Variable(_) | ExprKind::FunctionValue(_) => {}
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

pub fn try_walk_stmt_mut<V: TryAstMut + ?Sized>(v: &mut V, stmt: &mut Stmt) -> Result<(), V::Error> {
    match &mut stmt.kind {
        StmtKind::If { cond, body, r#else } => {
            v.visit_expr(cond)?;
            for s in body {
                v.visit_stmt(s)?;
            }
            for s in r#else {
                v.visit_stmt(s)?;
            }
        }
        StmtKind::Return(value) => {
            if let Some(expr) = value {
                v.visit_expr(expr)?;
            }
        }
        StmtKind::While(cond, body) => {
            v.visit_expr(cond)?;
            for s in body {
                v.visit_stmt(s)?;
            }
        }
        StmtKind::For {
            init,
            cond,
            inc,
            body,
        } => {
            v.visit_stmt(init)?;
            v.visit_expr(cond)?;
            v.visit_expr(inc)?;
            for s in body {
                v.visit_stmt(s)?;
            }
        }
        StmtKind::VarDecl(_, _, _, value) => {
            if let Some(expr) = value {
                v.visit_expr(expr)?;
            }
        }
        StmtKind::Expr(expr) => v.visit_expr(expr)?,
        StmtKind::Fn(func) => {
            for s in &mut func.borrow_mut().body {
                v.visit_stmt(s)?;
            }
        }
        StmtKind::Struct(def) => {
            for s in &mut def.body {
                v.visit_stmt(s)?;
            }
            for c in &mut def.conditional {
                for s in &mut c.methods {
                    v.visit_stmt(s)?;
                }
            }
        }
        StmtKind::ExternBlock(stmts) => {
            for s in stmts {
                v.visit_stmt(s)?;
            }
        }
        StmtKind::Break
        | StmtKind::Continue
        | StmtKind::Prototype(_)
        | StmtKind::Protocol(_)
        | StmtKind::Type(..)
        | StmtKind::GlobalDecl(_) => {}
    }
    Ok(())
}

pub fn try_walk_expr_mut<V: TryAstMut + ?Sized>(v: &mut V, expr: &mut Expr) -> Result<(), V::Error> {
    match &mut expr.kind {
        ExprKind::Copy(inner)
        | ExprKind::DropClosure(inner)
        | ExprKind::Access(inner, _)
        | ExprKind::Coercion { expr: inner, .. } => v.visit_expr(inner)?,
        ExprKind::Sequence(effects, value) => {
            for e in effects {
                v.visit_expr(e)?;
            }
            v.visit_expr(value)?;
        }
        ExprKind::Temporary(value, _, cleanup) => {
            v.visit_expr(value)?;
            for e in cleanup {
                v.visit_expr(e)?;
            }
        }
        ExprKind::Closure(func) => {
            for s in &mut func.borrow_mut().body {
                v.visit_stmt(s)?;
            }
        }
        ExprKind::ClosureValue { captures, .. }
        | ExprKind::Array(captures)
        | ExprKind::Tuple(captures) => {
            for e in captures {
                v.visit_expr(e)?;
            }
        }
        ExprKind::UnaryOp(op) => v.visit_expr(&mut op.rhs)?,
        ExprKind::BinOp(op) => {
            v.visit_expr(&mut op.lhs)?;
            v.visit_expr(&mut op.rhs)?;
        }
        ExprKind::Call(call) => {
            v.visit_expr(&mut call.callee)?;
            for e in &mut call.args {
                v.visit_expr(e)?;
            }
        }
        ExprKind::Index(obj, idx) => {
            v.visit_expr(obj)?;
            v.visit_expr(idx)?;
        }
        ExprKind::StructInstantiation(inst) => {
            for (_, e) in &mut inst.fields {
                v.visit_expr(e)?;
            }
        }
        ExprKind::Record(fields) => {
            for (_, e) in fields {
                v.visit_expr(e)?;
            }
        }
        ExprKind::Match(m) => {
            v.visit_expr(&mut m.subject)?;
            for arm in &mut m.arms {
                v.visit_expr(&mut arm.value)?;
                for e in &mut arm.cleanup {
                    v.visit_expr(e)?;
                }
            }
        }
        ExprKind::Ternary { cond, then, r#else } => {
            v.visit_expr(cond)?;
            v.visit_expr(then)?;
            v.visit_expr(r#else)?;
        }
        ExprKind::Literal(_) | ExprKind::Variable(_) | ExprKind::FunctionValue(_) => {}
    }
    Ok(())
}

pub trait AstMut {
    fn visit_stmt(&mut self, stmt: &mut Stmt) {
        walk_stmt_mut(self, stmt);
    }

    fn visit_expr(&mut self, expr: &mut Expr) {
        walk_expr_mut(self, expr);
    }
}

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
