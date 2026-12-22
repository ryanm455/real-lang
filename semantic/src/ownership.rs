//! Insert deterministic cleanup after desugaring, while lexical scopes and
//! returns are still explicit. Each local has a distinct symbol after lowering.
use std::collections::{HashMap, HashSet};

use errors::{Diagnostic, SimpleSpan};
use symbols::interner::Symbol;
use syntax::ast::{
    BinOp, BinOpExpr, Expr, ExprKind, Literal, MatchArm, MatchExpr, ParamMode, Stmt, StmtKind,
};
use syntax::ty::{BuiltinType, Type, TypeId, TypeKind};
use syntax::type_provider::{TypeStorage, ValueSemantics};
use syntax::visit::{AstMut, AstVisit, walk_expr, walk_expr_mut, walk_stmt_mut};

use crate::invalid;

type Result<T> = std::result::Result<T, Diagnostic>;

#[derive(Clone)]
struct Binding {
    source: Symbol,
    local: Symbol,
    ty: Type,
    borrowed: bool,
    mutable: bool,
    state: OwnerState,
    drop_flag: Option<Symbol>,
}

#[derive(Clone, Copy)]
enum OwnerState {
    Live,
    Moved(SimpleSpan),
    MaybeMoved(SimpleSpan),
}

impl OwnerState {
    fn is_live(self) -> bool {
        matches!(self, Self::Live)
    }
}

struct LoopState {
    header: Vec<Binding>,
    exits: Vec<Vec<Binding>>,
}

struct Place {
    root: usize,
    fields: Vec<Symbol>,
    // A borrowed array element loans the containing buffer, not its offset.
    opaque: bool,
}

impl Place {
    fn overlaps(&self, other: &Self) -> bool {
        self.root == other.root
            && (self.fields.starts_with(&other.fields) || other.fields.starts_with(&self.fields))
    }
}

struct Ownership<'a> {
    store: &'a mut TypeStorage,
    bindings: Vec<Binding>,
    captures: usize,
    closure_captures: bool,
    // Header state and lexical depth for the innermost jump target.
    loops: Vec<LoopState>,
    // Flags are declared once per function even for locals introduced in
    // branch or match arms. Each actual initialization sets its flag live.
    flags: Vec<Stmt>,
    all_flags: HashSet<Symbol>,
    used_flags: HashSet<Symbol>,
    // Live only while evaluating a call's arguments. Fixed fields are
    // independent, but a buffer loan blocks operations that can relocate it.
    loans: Vec<(Place, ParamMode)>,
}

pub fn lower(ast: &mut Vec<Stmt>, store: &mut TypeStorage) -> Result<()> {
    let mut pass = Ownership::new(store);
    pass.block(ast)?;
    strip_unused_flags(ast, pass.flags, &pass.all_flags, &pass.used_flags);
    Ok(())
}

fn is_unused_flag_assign(expr: &Expr, unused: &HashSet<Symbol>) -> bool {
    matches!(
        &expr.kind,
        ExprKind::BinOp(op)
            if matches!(op.op, BinOp::Assign)
                && matches!(op.lhs.kind, ExprKind::Variable(name) if unused.contains(&name))
    )
}

struct StripUnusedFlags<'a> {
    unused: &'a HashSet<Symbol>,
}

impl StripUnusedFlags<'_> {
    fn strip_stmts(&mut self, stmts: &mut Vec<Stmt>) {
        stmts.retain(|stmt| {
            !matches!(&stmt.kind, StmtKind::Expr(e) if is_unused_flag_assign(e, self.unused))
        });
        for stmt in stmts {
            self.visit_stmt(stmt);
        }
    }
}

impl AstMut for StripUnusedFlags<'_> {
    fn visit_stmt(&mut self, stmt: &mut Stmt) {
        match &mut stmt.kind {
            // Nested functions already ran strip_unused_flags in lower_function.
            StmtKind::Fn(_) => {}
            StmtKind::Block(body) => self.strip_stmts(body),
            StmtKind::If { cond, body, r#else } => {
                self.visit_expr(cond);
                self.strip_stmts(body);
                self.strip_stmts(r#else);
            }
            StmtKind::While(cond, body) => {
                self.visit_expr(cond);
                self.strip_stmts(body);
            }
            StmtKind::For {
                init,
                cond,
                inc,
                body,
            } => {
                self.visit_stmt(init);
                self.visit_expr(cond);
                self.visit_expr(inc);
                self.strip_stmts(body);
            }
            _ => walk_stmt_mut(self, stmt),
        }
    }

    fn visit_expr(&mut self, expr: &mut Expr) {
        let unwrap_sequence = match &mut expr.kind {
            // Closures already ran strip_unused_flags in lower_function.
            ExprKind::Closure(_) => return,
            ExprKind::Sequence(effects, value) => {
                for effect in effects.iter_mut() {
                    self.visit_expr(effect);
                }
                self.visit_expr(value);
                effects.retain(|effect| !is_unused_flag_assign(effect, self.unused));
                effects.is_empty()
            }
            _ => {
                walk_expr_mut(self, expr);
                false
            }
        };
        if unwrap_sequence {
            let ExprKind::Sequence(_, value) =
                std::mem::replace(&mut expr.kind, ExprKind::Literal(Literal::Nil))
            else {
                unreachable!()
            };
            *expr = *value;
        }
    }
}

fn strip_unused_flags(
    stmts: &mut Vec<Stmt>,
    flags: Vec<Stmt>,
    all_flags: &HashSet<Symbol>,
    used_flags: &HashSet<Symbol>,
) {
    let unused: HashSet<Symbol> = all_flags.difference(used_flags).copied().collect();
    if !unused.is_empty() {
        let mut stripper = StripUnusedFlags { unused: &unused };
        stripper.strip_stmts(stmts);
    }
    let kept = flags.into_iter().filter(
        |stmt| matches!(stmt.kind, StmtKind::VarDecl(name, ..) if used_flags.contains(&name)),
    );
    stmts.splice(..0, kept);
}

struct VarUseCounter {
    counts: HashMap<Symbol, usize>,
}

impl AstVisit for VarUseCounter {
    fn visit_expr(&mut self, expr: &Expr) {
        if let ExprKind::Variable(name) = expr.kind {
            *self.counts.entry(name).or_insert(0) += 1;
        }
        walk_expr(self, expr);
    }
}

fn count_var_uses(expr: &Expr) -> HashMap<Symbol, usize> {
    let mut counter = VarUseCounter {
        counts: HashMap::new(),
    };
    counter.visit_expr(expr);
    counter.counts
}

pub(super) fn closure_cleanup(value: Expr, store: &mut TypeStorage) -> Result<Vec<Stmt>> {
    let mut cleanup = Vec::new();
    Ownership::new(store).drop_value(value, &mut cleanup)?;
    Ok(cleanup)
}

fn variable(name: Symbol, ty: Type, span: SimpleSpan) -> Expr {
    Expr::new(ExprKind::Variable(name), ty, span)
}

// Save a result before cleanup can invalidate its operands.
fn save(expr: &mut Expr, out: &mut Vec<Stmt>) {
    let name = Symbol::intern("result").fresh();
    let span = expr.span;
    let ty = expr.ty;
    let value = std::mem::replace(expr, variable(name, ty, span));
    out.push(Stmt::new(
        StmtKind::VarDecl(name, false, ty, Some(value)),
        span,
    ));
}

impl<'a> Ownership<'a> {
    fn new(store: &'a mut TypeStorage) -> Self {
        Self {
            store,
            bindings: Vec::new(),
            captures: 0,
            closure_captures: false,
            loops: Vec::new(),
            flags: Vec::new(),
            all_flags: HashSet::new(),
            used_flags: HashSet::new(),
            loans: Vec::new(),
        }
    }

    fn owned(&self, ty: Type) -> bool {
        self.store.requires_drop(ty)
    }

    fn lookup(&self, name: Symbol) -> Option<usize> {
        self.bindings.iter().rposition(|b| b.source == name)
    }

    fn flag_type(&mut self, span: SimpleSpan) -> Type {
        Type::new(self.store.add(TypeKind::Builtin(BuiltinType::Bool)), span)
    }

    fn new_flag(&mut self, ty: Type, live: bool) -> Option<Symbol> {
        if !self.owned(ty) || self.store.value_semantics(ty) != ValueSemantics::MoveOnly {
            return None;
        }
        let span = ty.span;
        let flag = Symbol::intern("ownership_live").fresh();
        let flag_type = self.flag_type(span);
        let value = Expr::new(ExprKind::Literal(Literal::Bool(live)), flag_type, span);
        self.all_flags.insert(flag);
        self.flags.push(Stmt::new(
            StmtKind::VarDecl(flag, true, flag_type, Some(value)),
            span,
        ));
        Some(flag)
    }

    fn set_flag(&mut self, flag: Symbol, live: bool, span: SimpleSpan) -> Expr {
        let ty = self.flag_type(span);
        Expr::new(
            ExprKind::BinOp(BinOpExpr {
                lhs: Box::new(variable(flag, ty, span)),
                op: BinOp::Assign,
                rhs: Box::new(Expr::new(ExprKind::Literal(Literal::Bool(live)), ty, span)),
            }),
            ty,
            span,
        )
    }

    fn with_flag(&mut self, expr: &mut Expr, flag: Symbol, live: bool) {
        let update = self.set_flag(flag, live, expr.span);
        let value = std::mem::replace(&mut expr.kind, ExprKind::Literal(Literal::Nil));
        expr.kind =
            ExprKind::Sequence(vec![update], Box::new(Expr::new(value, expr.ty, expr.span)));
    }

    fn drop_binding(&mut self, binding: &Binding, out: &mut Vec<Stmt>) -> Result<()> {
        if !self.owned(binding.ty) || matches!(binding.state, OwnerState::Moved(_)) {
            return Ok(());
        }
        let span = binding.ty.span;
        let value = variable(binding.local, binding.ty, span);
        if binding.state.is_live() {
            return self.drop_value(value, out);
        }
        let flag = binding
            .drop_flag
            .ok_or_else(|| invalid(span, "Missing ownership flag"))?;
        self.used_flags.insert(flag);
        let mut body = vec![];
        self.drop_value(value, &mut body)?;
        let cond = variable(flag, self.flag_type(span), span);
        out.push(Stmt::new(
            StmtKind::If {
                cond,
                body,
                r#else: Vec::new(),
            },
            span,
        ));
        Ok(())
    }

    fn release(&mut self, index: usize, out: &mut Vec<Stmt>) -> Result<()> {
        let b = self.bindings[index].clone();
        if b.borrowed {
            return Ok(());
        }
        self.drop_binding(&b, out)
    }

    fn drop_value(&mut self, value: Expr, out: &mut Vec<Stmt>) -> Result<()> {
        self.drop_fields(
            value,
            &mut |expr| {
                let span = expr.span;
                out.push(Stmt::new(StmtKind::Expr(expr), span));
            },
            &mut Vec::new(),
        )
    }

    fn drop_fields_vec(&mut self, value: Expr, path: &mut Vec<TypeId>) -> Result<Vec<Expr>> {
        let mut out = Vec::new();
        self.drop_fields(value, &mut |e| out.push(e), path)?;
        Ok(out)
    }

    fn drop_fields(
        &mut self,
        value: Expr,
        emit: &mut dyn FnMut(Expr),
        path: &mut Vec<TypeId>,
    ) -> Result<()> {
        let span = value.span;
        // Cleanup runs before native layout validation. Only ancestors form a cycle.
        let id = value.ty.get_id();
        if path.contains(&id) {
            return Err(invalid(span, "Recursive value has infinite size"));
        }
        match value.ty.get_kind(self.store).clone() {
            TypeKind::Callable(..) => {
                let nil = self.store.nil(span);
                emit(Expr::new(ExprKind::DropClosure(Box::new(value)), nil, span));
                return Ok(());
            }
            TypeKind::Composite(def) => {
                path.push(id);
                let (cases, fields, has_destructor) = {
                    let d = def.borrow();
                    (
                        d.cases.clone(),
                        d.fields
                            .iter()
                            .map(|(n, ty, _)| (*n, *ty))
                            .collect::<Vec<_>>(),
                        d.has_destructor(),
                    )
                };
                if !cases.is_empty() {
                    // The payload slots overlap. Dispatch by tag before projecting any field.
                    let nil = self.store.nil(span);
                    let mut arms = Vec::with_capacity(cases.len());
                    for case in cases {
                        let mut cleanup = vec![];
                        let mut binding = None;
                        if let Some(&(_, ty)) = fields.iter().find(|(n, _)| *n == case)
                            && self.owned(ty)
                        {
                            let local = case.fresh();
                            binding = Some(local);
                            cleanup = self.drop_fields_vec(variable(local, ty, span), path)?;
                        }
                        arms.push(MatchArm {
                            case,
                            binding,
                            value: Expr::new(ExprKind::Literal(Literal::Nil), nil, span),
                            cleanup,
                        });
                    }
                    emit(Expr::new(
                        ExprKind::Match(MatchExpr {
                            subject: Box::new(value),
                            consuming: true,
                            arms,
                        }),
                        nil,
                        span,
                    ));
                    path.pop();
                    return Ok(());
                }
                if has_destructor {
                    let call = crate::call_unary_method(
                        self.store,
                        value.ty,
                        value.clone(),
                        "drop",
                        None,
                        |_, span| invalid(span, "Missing destructor"),
                    )?;
                    emit(call);
                }
                for (name, ty) in fields.into_iter().rev() {
                    if self.owned(ty) {
                        self.drop_fields(
                            Expr::new(ExprKind::Access(Box::new(value.clone()), name), ty, span),
                            emit,
                            path,
                        )?;
                    }
                }
                path.pop();
            }
            TypeKind::Tuple(items) => {
                path.push(id);
                for (index, item_id) in items.into_iter().enumerate().rev() {
                    let ty = Type::new(item_id, span);
                    if self.owned(ty) {
                        let field = Symbol::intern(&index.to_string());
                        self.drop_fields(
                            Expr::new(ExprKind::Access(Box::new(value.clone()), field), ty, span),
                            emit,
                            path,
                        )?;
                    }
                }
                path.pop();
            }
            _ => {}
        }
        Ok(())
    }

    fn cleanup(&mut self, base: usize, out: &mut Vec<Stmt>) -> Result<()> {
        for i in (base..self.bindings.len()).rev() {
            self.release(i, out)?;
        }
        Ok(())
    }

    // Updating a nested field writes through every component of the path.
    fn check_write(&self, target: &Expr) -> Result<()> {
        let mut current = target;
        while let ExprKind::Access(base, field) = &current.kind {
            if let Some(def) = base.ty.get_kind(self.store).composite()
                && !def
                    .borrow()
                    .fields
                    .iter()
                    .any(|(name, _, mutable)| name == field && *mutable)
            {
                return Err(invalid(
                    current.span,
                    format!("Cannot assign to immutable field {field}"),
                ));
            }
            current = base;
        }
        let ExprKind::Variable(name) = current.kind else {
            return Err(invalid(
                current.span,
                "Assignment requires a mutable binding",
            ));
        };
        if !self
            .lookup(name)
            .is_some_and(|i| self.bindings[i].mutable && i >= self.captures)
        {
            return Err(Diagnostic::error(
                current.span,
                format!("Cannot assign to immutable variable: {name}"),
            ));
        }
        Ok(())
    }

    fn borrowed_result(&self, expr: &Expr) -> bool {
        matches!(&expr.kind, ExprKind::Call(c) if matches!(c.callee.ty.get_kind(self.store), TypeKind::Function(f) if f.borrows_result))
    }

    fn place(&self, expr: &Expr) -> Option<Place> {
        match &expr.kind {
            ExprKind::Variable(name) => Some(Place {
                root: self.lookup(*name)?,
                fields: vec![],
                opaque: false,
            }),
            ExprKind::Access(base, field) => {
                let mut place = self.place(base)?;
                if !place.opaque {
                    place.fields.push(*field);
                }
                Some(place)
            }
            ExprKind::Call(c) if self.borrowed_result(expr) => {
                let mut place = self.place(c.args.first()?)?;
                place.opaque = true;
                Some(place)
            }
            _ => None,
        }
    }

    fn argument(
        &mut self,
        arg: &mut Expr,
        mode: ParamMode,
        base: usize,
        borrows_result: bool,
    ) -> Result<()> {
        if mode == ParamMode::Mutate {
            self.check_write(arg)?;
        }
        let place = self.place(arg);
        // The receiver is reserved until all arguments have evaluated. Nested
        // reads such as xs.append(xs[0]) finish before mutation starts.
        if let Some(place) = &place
            && match mode {
                ParamMode::Mutate => self.loans.iter().any(|(loan, _)| place.overlaps(loan)),
                ParamMode::Borrow => self.loans[base..]
                    .iter()
                    .any(|(loan, mode)| *mode == ParamMode::Mutate && place.overlaps(loan)),
                ParamMode::Consume => false,
            }
        {
            return Err(invalid(
                arg.span,
                "Overlapping access to a mutable argument",
            ));
        }
        // A borrowed result may escape the call, so it still needs a named owner.
        if mode == ParamMode::Borrow
            && !borrows_result
            && self.owned(arg.ty)
            && self.is_temporary(arg)
        {
            self.expr(arg, true)?;
            let local = Symbol::intern("temporary").fresh();
            let cleanup = self.drop_fields_vec(variable(local, arg.ty, arg.span), &mut vec![])?;
            let value = std::mem::replace(arg, variable(local, arg.ty, arg.span));
            arg.kind = ExprKind::Temporary(Box::new(value), local, cleanup);
        } else {
            self.expr(arg, mode == ParamMode::Consume)?;
        }
        if let Some(place) = place
            && mode != ParamMode::Consume
        {
            self.loans.push((place, mode));
        }
        Ok(())
    }

    fn copy_error(&self, span: SimpleSpan, message: impl Into<String>) -> Diagnostic {
        let mut message = message.into();
        if !self.store.abstract_parameters.is_empty() {
            message.push_str(". A generic copy requires a Copyable bound");
        }
        invalid(span, message)
    }

    fn is_temporary(&self, expr: &Expr) -> bool {
        matches!(
            expr.kind,
            ExprKind::Call(_)
                | ExprKind::Record(_)
                | ExprKind::Tuple(_)
                | ExprKind::Array(_)
                | ExprKind::Match(_)
                | ExprKind::Closure(_)
                | ExprKind::FunctionValue(_)
                | ExprKind::Ternary { .. }
        ) && !self.borrowed_result(expr)
    }

    fn expr(&mut self, expr: &mut Expr, consume: bool) -> Result<()> {
        let semantics = self.store.value_semantics(expr.ty);
        let owner = semantics != ValueSemantics::Trivial;
        let span = expr.span;
        let borrowed = self.borrowed_result(expr);
        // Fresh results already own one reference. Only copies from existing
        // places and borrowed subscripts acquire another reference.
        if consume
            && (borrowed || matches!(expr.kind, ExprKind::Variable(_) | ExprKind::Access(..)))
            && semantics == ValueSemantics::Shared
        {
            self.expr(expr, false)?;
            let source = std::mem::replace(&mut expr.kind, ExprKind::Literal(Literal::Nil));
            expr.kind = ExprKind::Copy(Box::new(Expr::new(source, expr.ty, span)));
            return Ok(());
        }
        if borrowed && owner && consume {
            return Err(self.copy_error(span, "Moving an array element requires copyable elements"));
        }
        if owner && !consume && self.is_temporary(expr) {
            return Err(invalid(
                span,
                "Bind this temporary resource to a local before borrowing it",
            ));
        }
        match &mut expr.kind {
            ExprKind::Variable(name) => {
                let Some(i) = self.lookup(*name) else {
                    if owner && consume {
                        return Err(invalid(span, "Cannot move a non-local resource"));
                    }
                    return Ok(());
                };
                if owner
                    && i < self.captures
                    && !(self.closure_captures && semantics == ValueSemantics::Shared)
                {
                    return Err(invalid(
                        span,
                        if self.closure_captures {
                            "Closure captures must be Copyable; borrowed resources cannot escape"
                        } else {
                            "Pass the resource as a borrowed parameter instead of capturing it"
                        },
                    ));
                }
                if owner && consume && self.loans.iter().any(|(loan, _)| loan.root == i) {
                    return Err(invalid(span, format!("Overlapping access to {name}")));
                }
                let b = &mut self.bindings[i];
                match b.state {
                    OwnerState::Live => {}
                    OwnerState::Moved(moved_at) => {
                        return Err(
                            Diagnostic::error(span, format!("Use of moved value: {name}"))
                                .with_note(moved_at, "Ownership moved here")
                                .with_note(span, "Used after move"),
                        );
                    }
                    OwnerState::MaybeMoved(_) => {
                        return Err(invalid(
                            span,
                            format!(
                                "Resource {name} moved on only some paths; reinitialize it before use"
                            ),
                        ));
                    }
                }
                let flag = if owner && consume {
                    if b.borrowed {
                        return Err(
                            self.copy_error(span, format!("Cannot move borrowed parameter {name}"))
                        );
                    }
                    b.state = OwnerState::Moved(span);
                    b.drop_flag
                } else {
                    None
                };
                *name = b.local;
                if let Some(flag) = flag {
                    self.with_flag(expr, flag, false);
                }
            }
            ExprKind::Match(m) => self.match_expr(m, span)?,
            ExprKind::Ternary { cond, then, r#else } => {
                self.expr(cond, false)?;
                let before = self.bindings.clone();
                self.expr(then, true)?;
                let then_state = std::mem::replace(&mut self.bindings, before);
                self.expr(r#else, true)?;
                self.merge(&then_state, span)?;
            }
            ExprKind::Call(call) => {
                if let TypeKind::Function(f) = call.callee.ty.get_kind(self.store)
                    && f.name.as_str() == "drop"
                    && f.parent.is_some()
                {
                    return Err(invalid(span, "Destructors are called automatically"));
                }
                let base = self.loans.len();
                if matches!(call.callee.ty.get_kind(self.store), TypeKind::Callable(..)) {
                    self.argument(&mut call.callee, ParamMode::Borrow, base, false)?;
                }
                let Some(f) = call
                    .callee
                    .ty
                    .get_kind(self.store)
                    .signature(call.callee.span)
                else {
                    return Err(invalid(span, "Expected a resolved function"));
                };
                for (index, arg) in call.args.iter_mut().enumerate() {
                    self.argument(
                        arg,
                        f.params.get(index).map(|p| p.mode).unwrap_or_default(),
                        base,
                        f.borrows_result,
                    )?;
                }
                self.loans.truncate(base);
            }
            ExprKind::Access(base, _) => {
                if owner && consume {
                    return Err(self.copy_error(span, "Cannot move a resource out of a field"));
                }
                self.expr(base, false)?;
            }
            ExprKind::Record(fields) => {
                for (_, field) in fields {
                    self.expr(field, true)?;
                }
            }
            ExprKind::BinOp(op) => {
                if matches!(op.op, BinOp::Assign) {
                    if self.owned(op.lhs.ty) {
                        return Err(invalid(
                            span,
                            "Resource assignment must be a separate statement",
                        ));
                    }
                    self.check_write(&op.lhs)?;
                    if let Some(place) = self.place(&op.lhs)
                        && self.loans.iter().any(|(loan, _)| place.overlaps(loan))
                    {
                        return Err(invalid(span, "Overlapping access during assignment"));
                    }
                }
                self.expr(&mut op.lhs, false)?;
                if matches!(op.op, BinOp::And | BinOp::Or) {
                    let skipped = self.bindings.clone();
                    self.expr(&mut op.rhs, false)?;
                    self.merge(&skipped, span)?;
                } else {
                    self.expr(&mut op.rhs, false)?;
                }
            }
            ExprKind::UnaryOp(op) => self.expr(&mut op.rhs, false)?,
            ExprKind::Tuple(items) | ExprKind::Array(items) => {
                for item in items {
                    self.expr(item, true)?;
                }
            }
            ExprKind::Closure(f) => self.lower_function(f, span, true)?,
            ExprKind::Literal(_) | ExprKind::FunctionValue(_) => {}
            _ => return Err(invalid(span, "Unexpected expression after desugaring")),
        }
        Ok(())
    }

    fn match_expr(&mut self, m: &mut MatchExpr, span: SimpleSpan) -> Result<()> {
        let consume = m.consuming || self.is_temporary(&m.subject);
        let loans = self.loans.len();
        self.argument(
            &mut m.subject,
            if consume {
                ParamMode::Consume
            } else {
                ParamMode::Borrow
            },
            loans,
            true,
        )?;
        let TypeKind::Composite(def) = m.subject.ty.get_kind(self.store).clone() else {
            return Err(invalid(span, "Expected enum subject"));
        };
        let before = self.bindings.clone();
        let mut joined: Option<Vec<Binding>> = None;
        for arm in &mut m.arms {
            self.bindings.clone_from(&before);
            let mut arm_flag = None;
            if let Some(name) = &mut arm.binding {
                let ty = def
                    .borrow()
                    .fields
                    .iter()
                    .find(|(n, _, _)| *n == arm.case)
                    .unwrap()
                    .1;
                let local = name.fresh();
                if consume {
                    arm_flag = self.new_flag(ty, false);
                }
                self.bindings.push(Binding {
                    source: *name,
                    local,
                    ty,
                    mutable: false,
                    borrowed: !consume,
                    state: OwnerState::Live,
                    drop_flag: arm_flag,
                });
                *name = local;
            }
            self.expr(&mut arm.value, true)?;
            if let Some(flag) = arm_flag {
                self.with_flag(&mut arm.value, flag, true);
            }
            if arm.binding.is_some() {
                let b = self.bindings.pop().unwrap();
                if consume && self.owned(b.ty) && !matches!(b.state, OwnerState::Moved(_)) {
                    let effects =
                        self.drop_fields_vec(variable(b.local, b.ty, span), &mut vec![])?;
                    if b.state.is_live() {
                        arm.cleanup.extend(effects);
                    } else {
                        let flag = b
                            .drop_flag
                            .ok_or_else(|| invalid(span, "Missing ownership flag"))?;
                        self.used_flags.insert(flag);
                        let nil = self.store.nil(span);
                        let nothing = Expr::new(ExprKind::Literal(Literal::Nil), nil, span);
                        arm.cleanup.push(Expr::new(
                            ExprKind::Ternary {
                                cond: Box::new(variable(flag, self.flag_type(span), span)),
                                then: Box::new(Expr::new(
                                    ExprKind::Sequence(effects, Box::new(nothing.clone())),
                                    nil,
                                    span,
                                )),
                                r#else: Box::new(nothing),
                            },
                            nil,
                            span,
                        ));
                    }
                }
            }
            if let Some(ref state) = joined {
                self.merge(state, span)?;
            }
            joined = Some(self.bindings.clone());
        }
        self.bindings = joined.unwrap_or(before);
        self.loans.truncate(loans);
        Ok(())
    }

    // Only paths that reach the join participate. Maybe-moved bindings can
    // be reinitialized or cleaned up, but cannot be read or borrowed.
    fn merge(&mut self, other: &[Binding], span: SimpleSpan) -> Result<()> {
        for (a, b) in self.bindings.iter_mut().zip(other) {
            a.state = match (a.state, b.state) {
                (OwnerState::Live, OwnerState::Live) => OwnerState::Live,
                (OwnerState::Moved(site), OwnerState::Moved(_)) => OwnerState::Moved(site),
                (OwnerState::MaybeMoved(site), _)
                | (_, OwnerState::MaybeMoved(site))
                | (OwnerState::Live, OwnerState::Moved(site))
                | (OwnerState::Moved(site), OwnerState::Live) => {
                    if a.drop_flag.is_none() {
                        return Err(invalid(span, "Missing ownership flag at join"));
                    }
                    OwnerState::MaybeMoved(site)
                }
            }
        }
        Ok(())
    }

    fn loop_back_edge(&self, header: &[Binding], span: SimpleSpan) -> Result<()> {
        let compatible = |expected, actual| {
            matches!(
                (expected, actual),
                (OwnerState::MaybeMoved(_), _)
                    | (OwnerState::Live, OwnerState::Live)
                    | (OwnerState::Moved(_), OwnerState::Moved(_))
            )
        };
        for (actual, expected) in self.bindings.iter().zip(header) {
            if !compatible(expected.state, actual.state) {
                return Err(invalid(
                    span,
                    format!(
                        "Resource {} has a different ownership state at the loop back edge; reinitialize it before continuing",
                        actual.source
                    ),
                ));
            }
        }
        Ok(())
    }

    fn branch(&mut self, stmt: &mut Stmt) -> Result<bool> {
        let StmtKind::If { cond, body, r#else } = &mut stmt.kind else {
            return Err(invalid(stmt.span, "Invalid branch"));
        };
        self.expr(cond, false)?;
        let before = self.bindings.clone();
        let then_returns = self.block(body)?;
        let then_state = std::mem::replace(&mut self.bindings, before);
        let else_returns = if r#else.is_empty() {
            false
        } else {
            self.block(r#else)?
        };
        if else_returns {
            self.bindings = then_state;
        } else if !then_returns {
            self.merge(&then_state, stmt.span)?;
        }
        Ok(then_returns && else_returns)
    }

    fn loop_body(&mut self, cond: &mut Expr, body: &mut Vec<Stmt>, span: SimpleSpan) -> Result<()> {
        let before = self.bindings.clone();
        self.expr(cond, false)?;
        self.loop_back_edge(&before, span)?;
        self.loops.push(LoopState {
            header: before.clone(),
            exits: vec![],
        });
        let terminates = self.block(body)?;
        let loop_state = self.loops.pop().expect("innermost loop");
        if !terminates {
            self.loop_back_edge(&before, span)?;
        }
        self.bindings = before;
        for exit in &loop_state.exits {
            self.merge(exit, span)?;
        }
        Ok(())
    }

    fn assignment(
        &mut self,
        lhs: &mut Expr,
        rhs: &mut Expr,
        out: &mut Vec<Stmt>,
    ) -> Result<Option<Symbol>> {
        if matches!(lhs.kind, ExprKind::Access(..)) {
            self.check_write(lhs)?;
            self.expr(rhs, true)?;
            // Check the root after evaluating the replacement in case it moved.
            self.expr(lhs, false)?;
            save(rhs, out);
            self.drop_value(lhs.clone(), out)?;
            return Ok(None);
        }
        let ExprKind::Variable(name) = lhs.kind else {
            return Err(invalid(lhs.span, "Only local resources can be reassigned"));
        };
        let i = self
            .lookup(name)
            .ok_or_else(|| invalid(lhs.span, "Cannot replace a non-local resource"))?;
        if !self.bindings[i].mutable || i < self.captures {
            return Err(Diagnostic::error(
                lhs.span,
                format!("Cannot assign to immutable variable: {name}"),
            ));
        }
        self.expr(rhs, true)?;
        save(rhs, out);
        // A mutable borrow owns no cleanup at scope exit, but replacing
        // its contents still releases the old value on the caller's behalf.
        let binding = self.bindings[i].clone();
        self.drop_binding(&binding, out)?;
        self.bindings[i].state = OwnerState::Live;
        lhs.kind = ExprKind::Variable(binding.local);
        Ok(binding.drop_flag)
    }

    fn return_value(&mut self, value: &mut Expr) -> Result<()> {
        let counts = count_var_uses(value);
        self.return_expr(value, &counts)
    }

    fn return_expr(&mut self, value: &mut Expr, counts: &HashMap<Symbol, usize>) -> Result<()> {
        // The local will never be read again on this path. Transfer its
        // existing retained reference instead of copying and releasing it.
        // Borrowed or captured places do not own that reference, and a local
        // mentioned more than once in the return expression must still be copied.
        if let ExprKind::Variable(name) = value.kind
            && self.store.value_semantics(value.ty) == ValueSemantics::Shared
            && counts.get(&name) == Some(&1)
            && let Some(index) = self.lookup(name)
            && index >= self.captures
            && !self.bindings[index].borrowed
        {
            self.expr(value, false)?;
            self.bindings[index].state = OwnerState::Moved(value.span);
            return Ok(());
        }
        match &mut value.kind {
            ExprKind::Record(fields) => {
                for (_, field) in fields {
                    self.return_expr(field, counts)?;
                }
                Ok(())
            }
            ExprKind::Tuple(items) | ExprKind::Array(items) => {
                for item in items {
                    self.return_expr(item, counts)?;
                }
                Ok(())
            }
            _ => self.expr(value, true),
        }
    }

    // Returns true when no path falls through to the next statement.
    fn lower_function(
        &mut self,
        f: &mut syntax::ast::Function,
        span: SimpleSpan,
        closure_captures: bool,
    ) -> Result<()> {
        let mut bindings = self.bindings.clone();
        for binding in &mut bindings {
            binding.borrowed = true;
        }
        bindings.extend(f.prototype.params.iter().map(|p| Binding {
            source: p.name,
            local: p.name,
            ty: p.ty,
            borrowed: p.mode != ParamMode::Consume,
            mutable: p.mode == ParamMode::Mutate,
            state: OwnerState::Live,
            drop_flag: None,
        }));
        let return_type = f.prototype.ty;
        let mut function = Ownership::new(self.store);
        function.bindings = bindings;
        function.captures = self.bindings.len();
        function.closure_captures = closure_captures;
        for i in function.captures..function.bindings.len() {
            if !function.bindings[i].borrowed {
                function.bindings[i].drop_flag = function.new_flag(function.bindings[i].ty, true);
            }
        }
        let returns = function.block(&mut f.body)?;
        // Explicit returns already clean up the whole function. On
        // fallthrough the block released locals but not parameters.
        if !returns {
            function.cleanup(function.captures, &mut f.body)?;
        }
        strip_unused_flags(
            &mut f.body,
            function.flags,
            &function.all_flags,
            &function.used_flags,
        );
        if !matches!(return_type.get_kind(self.store), TypeKind::Nil) && !returns {
            return Err(invalid(span, "Missing return on a reachable path"));
        }
        Ok(())
    }

    fn block(&mut self, body: &mut Vec<Stmt>) -> Result<bool> {
        let base = self.bindings.len();
        let mut returns = false;
        for mut stmt in std::mem::take(body) {
            if returns {
                break;
            }
            let span = stmt.span;
            let mut set_live_after = None;
            match &mut stmt.kind {
                StmtKind::Block(inner) => returns = self.block(inner)?,
                StmtKind::Fn(f) => self.lower_function(f, span, false)?,
                StmtKind::VarDecl(name, mutable, ty, init) => {
                    if let Some(value) = init {
                        self.expr(value, true)?;
                    } else if self.owned(*ty) {
                        return Err(invalid(stmt.span, "An owned resource needs an initializer"));
                    }
                    let source = *name;
                    if self.lookup(source).is_some() {
                        *name = source.fresh();
                    }
                    set_live_after = self.new_flag(*ty, false);
                    self.bindings.push(Binding {
                        source,
                        local: *name,
                        ty: *ty,
                        borrowed: false,
                        mutable: *mutable,
                        state: OwnerState::Live,
                        drop_flag: set_live_after,
                    });
                }
                StmtKind::Return(result) => {
                    if let Some(e) = result {
                        self.return_value(e)?;
                        if self.bindings.iter().any(|b| {
                            !b.borrowed
                                && !matches!(b.state, OwnerState::Moved(_))
                                && self.owned(b.ty)
                        }) {
                            save(e, body);
                        }
                    }
                    self.cleanup(0, body)?;
                    returns = true;
                }
                StmtKind::Expr(e) => {
                    if let ExprKind::BinOp(op) = &mut e.kind
                        && matches!(op.op, BinOp::Assign)
                        && self.owned(op.lhs.ty)
                    {
                        set_live_after = self.assignment(&mut op.lhs, &mut op.rhs, body)?;
                    } else {
                        let discarded = self.owned(e.ty) && self.is_temporary(e);
                        self.expr(e, discarded)?;
                        if discarded {
                            save(e, body);
                            let StmtKind::Expr(value) = stmt.kind else {
                                unreachable!()
                            };
                            self.drop_value(value, body)?;
                            continue;
                        }
                    }
                }
                StmtKind::Break | StmtKind::Continue => {
                    let is_break = matches!(stmt.kind, StmtKind::Break);
                    let keyword = if is_break { "break" } else { "continue" };
                    let current = self
                        .loops
                        .last()
                        .ok_or_else(|| invalid(stmt.span, format!("{keyword} outside a loop")))?;
                    let depth = current.header.len();
                    if !is_break {
                        self.loop_back_edge(&current.header, stmt.span)?;
                    } else {
                        self.loops
                            .last_mut()
                            .expect("innermost loop")
                            .exits
                            .push(self.bindings[..depth].to_vec());
                    }
                    self.cleanup(depth, body)?;
                    returns = true;
                }
                StmtKind::If { .. } => returns = self.branch(&mut stmt)?,
                StmtKind::While(cond, inner) => self.loop_body(cond, inner, stmt.span)?,
                StmtKind::For {
                    init,
                    cond,
                    inc,
                    body: inner,
                } => {
                    let StmtKind::VarDecl(name, mutable, ty, value) = &mut init.kind else {
                        return Err(invalid(init.span, "Expected loop binding"));
                    };
                    if self.owned(*ty) {
                        return Err(invalid(
                            init.span,
                            "Declare an owned resource before the loop",
                        ));
                    }
                    if let Some(e) = value {
                        self.expr(e, false)?;
                    }
                    let source = *name;
                    *name = source.fresh();
                    self.bindings.push(Binding {
                        source,
                        local: *name,
                        ty: *ty,
                        borrowed: false,
                        mutable: *mutable,
                        state: OwnerState::Live,
                        drop_flag: None,
                    });
                    let before = self.bindings.clone();
                    self.expr(inc, false)?;
                    self.loop_back_edge(&before, inc.span)?;
                    self.loop_body(cond, inner, stmt.span)?;
                    self.bindings.pop();
                }
                _ => {}
            }
            body.push(stmt);
            if let Some(flag) = set_live_after {
                let update = self.set_flag(flag, true, span);
                body.push(Stmt::new(StmtKind::Expr(update), span));
            }
        }
        if !returns {
            self.cleanup(base, body)?;
        }
        self.bindings.truncate(base);
        Ok(returns)
    }
}
