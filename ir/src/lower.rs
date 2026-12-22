//! Lower post-`lambda_lift` AST into typed CFG MIR.
use std::collections::HashSet;

use errors::{Diagnostic, FileId, SimpleSpan};
use symbols::{interner::Symbol, table::SymbolTable};
use syntax::{
    ast::{self, BinOp, Expr, ExprKind, Literal, ParamMode, Stmt, StmtKind},
    ty::{BufferOp, BuiltinType, Type, TypeKind},
    type_provider::TypeStorage,
};

use crate::mir::*;

fn unsupported(span: SimpleSpan, msg: impl Into<String>) -> Diagnostic {
    Diagnostic::error(span, format!("Unsupported operation: {}", msg.into()))
}

fn is_nil(ty: Type, store: &TypeStorage) -> bool {
    matches!(
        ty.get_kind(store),
        TypeKind::Nil | TypeKind::Builtin(BuiltinType::Void)
    )
}

pub fn lower_program(
    ast: Vec<Stmt>,
    file_id: FileId,
    store: TypeStorage,
) -> Result<Program, Diagnostic> {
    let mut globals = Vec::new();
    let mut global_names = HashSet::new();
    let mut prototypes = Vec::new();
    let mut raw_funcs = Vec::new();

    for stmt in ast {
        match stmt.kind {
            StmtKind::Prototype(proto) => prototypes.push(proto),
            StmtKind::GlobalDecl((name, ty)) => {
                if !global_names.insert(name) {
                    return Err(unsupported(
                        ty.span,
                        format!("Global shadowing is unsupported: {name}"),
                    ));
                }
                globals.push((name, ty));
            }
            StmtKind::Fn(func) => raw_funcs.push(*func),
            other => {
                return Err(unsupported(
                    stmt.span,
                    format!("Unexpected top-level statement in IR lowering: {other:?}"),
                ));
            }
        }
    }

    let mut functions = Vec::with_capacity(raw_funcs.len());
    for func in raw_funcs {
        let ir_func = lower_function(&func, &global_names, &store)?;
        functions.push(ir_func);
    }

    Ok(Program {
        globals,
        prototypes,
        functions,
        file_id,
        store,
    })
}

struct LoopTarget {
    exit: BlockId,
    next: BlockId,
    next_reached: bool,
}

struct Lowerer<'a> {
    store: &'a TypeStorage,
    globals: &'a HashSet<Symbol>,
    locals: Vec<LocalDecl>,
    blocks: Vec<Block>,
    current: BlockId,
    terminated: bool,
    env: SymbolTable<LocalId>,
    loops: Vec<LoopTarget>,
}

fn lower_function(
    func: &ast::Function,
    globals: &HashSet<Symbol>,
    store: &TypeStorage,
) -> Result<Function, Diagnostic> {
    let mut lowerer = Lowerer {
        store,
        globals,
        locals: Vec::new(),
        blocks: vec![Block {
            insts: Vec::new(),
            term: Terminator::Unreachable,
        }],
        current: BlockId(0),
        terminated: false,
        env: SymbolTable::new(),
        loops: Vec::new(),
    };
    lowerer.env.enter_scope();
    let mut params = Vec::with_capacity(func.prototype.params.len());
    for param in &func.prototype.params {
        let id = lowerer.new_local(
            param.name,
            param.ty,
            param.mode == ParamMode::Mutate,
            Some(param.mode),
        );
        lowerer.env.add_symbol(param.name, id);
        params.push(id);
    }

    for stmt in &func.body {
        if lowerer.terminated {
            break;
        }
        lowerer.lower_stmt(stmt)?;
    }

    if !lowerer.terminated {
        if !is_nil(func.prototype.ty, store) {
            return Err(unsupported(
                func.prototype.ty.span,
                format!("Missing return in {}", func.prototype.name),
            ));
        }
        lowerer.terminate(Terminator::Return(None));
    }
    lowerer.env.exit_scope();

    let is_stdlib = store.is_stdlib_file(func.prototype.ty.span.file_id);
    Ok(Function {
        prototype: func.prototype.clone(),
        params,
        locals: lowerer.locals,
        blocks: lowerer.blocks,
        is_stdlib,
    })
}

impl Lowerer<'_> {
    fn new_local(
        &mut self,
        name: Symbol,
        ty: Type,
        mutable: bool,
        param_mode: Option<ParamMode>,
    ) -> LocalId {
        let id = LocalId(self.locals.len() as u32);
        self.locals.push(LocalDecl {
            name,
            ty,
            mutable,
            param_mode,
        });
        id
    }

    fn temp(&mut self, ty: Type) -> LocalId {
        self.new_local(Symbol::intern("_t"), ty, false, None)
    }

    fn new_block(&mut self) -> BlockId {
        let id = BlockId(self.blocks.len() as u32);
        self.blocks.push(Block {
            insts: Vec::new(),
            term: Terminator::Unreachable,
        });
        id
    }

    fn switch_to(&mut self, bb: BlockId) {
        self.current = bb;
        self.terminated = false;
    }

    fn emit(&mut self, inst: Inst) {
        debug_assert!(!self.terminated);
        self.blocks[self.current.index()].insts.push(inst);
    }

    fn terminate(&mut self, term: Terminator) {
        debug_assert!(!self.terminated);
        self.blocks[self.current.index()].term = term;
        self.terminated = true;
    }

    fn lower_block(&mut self, stmts: &[Stmt]) -> Result<(), Diagnostic> {
        self.env.enter_scope();
        for stmt in stmts {
            if self.terminated {
                break;
            }
            self.lower_stmt(stmt)?;
        }
        self.env.exit_scope();
        Ok(())
    }

    fn lower_stmt(&mut self, stmt: &Stmt) -> Result<(), Diagnostic> {
        match &stmt.kind {
            StmtKind::Block(body) => self.lower_block(body),
            StmtKind::If { cond, body, r#else } => self.lower_if(cond, body, r#else),
            StmtKind::While(cond, body) => self.lower_loop(None, cond, None, body),
            StmtKind::For {
                init,
                cond,
                inc,
                body,
            } => self.lower_loop(Some(init), cond, Some(inc), body),
            StmtKind::Break => {
                let Some(target) = self.loops.last() else {
                    return Err(unsupported(stmt.span, "Loop jump outside a loop"));
                };
                self.terminate(Terminator::Jump(target.exit));
                Ok(())
            }
            StmtKind::Continue => {
                let Some(target) = self.loops.last_mut() else {
                    return Err(unsupported(stmt.span, "Loop jump outside a loop"));
                };
                target.next_reached = true;
                let next = target.next;
                self.terminate(Terminator::Jump(next));
                Ok(())
            }
            StmtKind::Return(expr) => {
                let val = if let Some(expr) = expr {
                    let op = self.lower_expr(expr)?;
                    if is_nil(expr.ty, self.store) {
                        None
                    } else {
                        Some(op)
                    }
                } else {
                    None
                };
                self.terminate(Terminator::Return(val));
                Ok(())
            }
            StmtKind::VarDecl(name, mutable, ty, init) => {
                let Some(init) = init else {
                    return Err(unsupported(
                        stmt.span,
                        "Variable declaration without value not supported",
                    ));
                };
                let local = self.new_local(*name, *ty, *mutable, None);
                self.lower_let_into(local, init)?;
                self.env.add_symbol(*name, local);
                Ok(())
            }
            StmtKind::Expr(expr) => {
                self.lower_expr(expr)?;
                Ok(())
            }
            other => Err(unsupported(
                stmt.span,
                format!("Unsupported statement: {other:?}"),
            )),
        }
    }

    fn lower_if(&mut self, cond: &Expr, then: &[Stmt], else_: &[Stmt]) -> Result<(), Diagnostic> {
        let cond_op = self.lower_expr(cond)?;
        let then_bb = self.new_block();
        if else_.is_empty() {
            let merge_bb = self.new_block();
            self.terminate(Terminator::Branch {
                cond: cond_op,
                then_bb,
                else_bb: merge_bb,
            });
            self.switch_to(then_bb);
            self.lower_block(then)?;
            if !self.terminated {
                self.terminate(Terminator::Jump(merge_bb));
            }
            self.switch_to(merge_bb);
            return Ok(());
        }

        let else_bb = self.new_block();
        self.terminate(Terminator::Branch {
            cond: cond_op,
            then_bb,
            else_bb,
        });

        self.switch_to(then_bb);
        self.lower_block(then)?;
        let then_end = (!self.terminated).then_some(self.current);

        self.switch_to(else_bb);
        self.lower_block(else_)?;
        let else_end = (!self.terminated).then_some(self.current);

        if then_end.is_some() || else_end.is_some() {
            let merge_bb = self.new_block();
            if let Some(bb) = then_end {
                self.blocks[bb.index()].term = Terminator::Jump(merge_bb);
            }
            if let Some(bb) = else_end {
                self.blocks[bb.index()].term = Terminator::Jump(merge_bb);
            }
            self.switch_to(merge_bb);
        }
        Ok(())
    }

    fn lower_loop(
        &mut self,
        init: Option<&Stmt>,
        cond: &Expr,
        inc: Option<&Expr>,
        body: &[Stmt],
    ) -> Result<(), Diagnostic> {
        if let Some(init) = init {
            self.env.enter_scope();
            self.lower_stmt(init)?;
        }
        let header_bb = self.new_block();
        let body_bb = self.new_block();
        let end_bb = self.new_block();
        let next_bb = if inc.is_some() {
            self.new_block()
        } else {
            header_bb
        };

        self.terminate(Terminator::Jump(header_bb));
        self.switch_to(header_bb);
        let cond_op = self.lower_expr(cond)?;
        self.terminate(Terminator::Branch {
            cond: cond_op,
            then_bb: body_bb,
            else_bb: end_bb,
        });

        self.loops.push(LoopTarget {
            exit: end_bb,
            next: next_bb,
            next_reached: false,
        });
        self.switch_to(body_bb);
        self.lower_block(body)?;
        let mut next_reached = self.loops.pop().unwrap().next_reached;
        if !self.terminated {
            next_reached = true;
            self.terminate(Terminator::Jump(next_bb));
        }

        if let Some(inc) = inc {
            self.switch_to(next_bb);
            if next_reached {
                self.lower_expr(inc)?;
                self.terminate(Terminator::Jump(header_bb));
            } else {
                self.terminate(Terminator::Unreachable);
            }
        }

        self.switch_to(end_bb);
        if init.is_some() {
            self.env.exit_scope();
        }
        Ok(())
    }

    /// Lower an initializer directly into `local` (owning independent storage for indirect values).
    fn lower_let_into(&mut self, local: LocalId, value: &Expr) -> Result<(), Diagnostic> {
        let fresh = self.produces_fresh_value(value);
        if fresh {
            let op = self.lower_expr_into(value, Some(local))?;
            if op != Operand::Local(local) {
                self.emit(Inst::Assign {
                    dst: local,
                    src: op,
                    snapshot: false,
                });
            }
        } else if let Some(place) = self.try_lower_place(value)? {
            self.emit(Inst::ReadPlace {
                dst: local,
                src: place,
                snapshot: true,
            });
        } else {
            let op = self.lower_expr(value)?;
            self.emit(Inst::Assign {
                dst: local,
                src: op,
                snapshot: true,
            });
        }
        Ok(())
    }

    fn produces_fresh_value(&self, expr: &Expr) -> bool {
        match &expr.kind {
            ExprKind::Sequence(_, inner) | ExprKind::Temporary(inner, _, _) => {
                self.produces_fresh_value(inner)
            }
            ExprKind::Copy(_)
            | ExprKind::Record(_)
            | ExprKind::Tuple(_)
            | ExprKind::Array(_)
            | ExprKind::Literal(_)
            | ExprKind::UnaryOp(_)
            | ExprKind::Match(_)
            | ExprKind::Try { .. }
            | ExprKind::Ternary { .. }
            | ExprKind::FunctionValue(_)
            | ExprKind::ClosureValue { .. } => true,
            ExprKind::BinOp(op) => matches!(op.op, BinOp::And | BinOp::Or),
            ExprKind::Call(call) => !matches!(
                call.callee.ty.get_kind(self.store),
                TypeKind::Function(f) if matches!(f.buffer_op, Some((BufferOp::Load, _)))
            ),
            _ => false,
        }
    }

    fn can_pass_without_snapshot(&self, expr: &Expr) -> bool {
        match &expr.kind {
            ExprKind::Sequence(_, inner) => self.can_pass_without_snapshot(inner),
            ExprKind::Temporary(..) => true,
            ExprKind::Variable(name) => self.env.lookup(name).is_some(),
            ExprKind::Access(base, _) => self.can_pass_without_snapshot(base),
            _ => self.produces_fresh_value(expr),
        }
    }

    fn root_local(&self, expr: &Expr) -> Option<Symbol> {
        match &expr.kind {
            ExprKind::Variable(name) => self.env.lookup(name).map(|_| *name),
            ExprKind::Access(base, _) => self.root_local(base),
            ExprKind::Sequence(_, inner) => self.root_local(inner),
            _ => None,
        }
    }

    fn try_lower_place(&mut self, expr: &Expr) -> Result<Option<Place>, Diagnostic> {
        let mut fields = Vec::new();
        let mut cur = expr;
        while let ExprKind::Access(base, field) = &cur.kind {
            fields.push((*field, cur.ty));
            cur = base;
        }
        let ExprKind::Variable(name) = cur.kind else {
            return Ok(None);
        };
        fields.reverse();
        let root = if let Some(&id) = self.env.lookup(&name) {
            PlaceRoot::Local(id)
        } else if self.globals.contains(&name) {
            PlaceRoot::Global(name, cur.ty)
        } else {
            return Err(Diagnostic::error(
                cur.span,
                format!("Undefined variable: {name}"),
            ));
        };
        Ok(Some(Place {
            root,
            fields,
            ty: expr.ty,
            span: expr.span,
        }))
    }

    fn lower_place(&mut self, expr: &Expr) -> Result<Place, Diagnostic> {
        if let Some(place) = self.try_lower_place(expr)? {
            return Ok(place);
        }
        Err(unsupported(
            expr.span,
            format!("Unsupported mutable place: {:?}", expr.kind),
        ))
    }

    fn lower_expr(&mut self, expr: &Expr) -> Result<Operand, Diagnostic> {
        self.lower_expr_into(expr, None)
    }

    fn lower_expr_into(
        &mut self,
        expr: &Expr,
        dst_hint: Option<LocalId>,
    ) -> Result<Operand, Diagnostic> {
        let dst = |this: &mut Self| dst_hint.unwrap_or_else(|| this.temp(expr.ty));
        match &expr.kind {
            ExprKind::Sequence(effects, value) => {
                for effect in effects {
                    self.lower_expr(effect)?;
                }
                self.lower_expr_into(value, dst_hint)
            }
            ExprKind::Temporary(inner, name, cleanup) => {
                let local = self.new_local(*name, inner.ty, false, None);
                let op = self.lower_expr_into(inner, Some(local))?;
                if op != Operand::Local(local) {
                    self.emit(Inst::Assign {
                        dst: local,
                        src: op,
                        snapshot: false,
                    });
                }
                self.env.add_symbol(*name, local);
                for dtor in cleanup {
                    self.lower_expr(dtor)?;
                }
                Ok(Operand::Local(local))
            }
            ExprKind::Copy(inner) => {
                let src = self.lower_expr(inner)?;
                let id = dst(self);
                self.emit(Inst::CopyValue {
                    dst: id,
                    src,
                    ty: inner.ty,
                });
                Ok(Operand::Local(id))
            }
            ExprKind::Literal(Literal::Str(s)) => {
                let id = dst(self);
                self.emit(Inst::StringLit {
                    dst: id,
                    ty: expr.ty,
                    bytes: s.as_bytes().to_vec(),
                    span: expr.span,
                });
                Ok(Operand::Local(id))
            }
            ExprKind::Literal(lit) => Ok(Operand::Const(lit.clone(), expr.ty)),
            ExprKind::Variable(name) => {
                if let Some(&id) = self.env.lookup(name) {
                    Ok(Operand::Local(id))
                } else if self.globals.contains(name) {
                    Ok(Operand::Global(*name, expr.ty))
                } else {
                    Err(Diagnostic::error(
                        expr.span,
                        format!("Undefined variable: {name}"),
                    ))
                }
            }
            ExprKind::Access(base, field) => {
                if let Some(place) = self.try_lower_place(expr)? {
                    let id = dst(self);
                    self.emit(Inst::ReadPlace {
                        dst: id,
                        src: place,
                        snapshot: false,
                    });
                    return Ok(Operand::Local(id));
                }
                let base_op = self.lower_expr(base)?;
                let base_local = match base_op {
                    Operand::Local(id) => id,
                    other => {
                        let tmp = self.temp(base.ty);
                        self.emit(Inst::Assign {
                            dst: tmp,
                            src: other,
                            snapshot: false,
                        });
                        tmp
                    }
                };
                let place = Place {
                    root: PlaceRoot::Local(base_local),
                    fields: vec![(*field, expr.ty)],
                    ty: expr.ty,
                    span: expr.span,
                };
                let id = dst(self);
                self.emit(Inst::ReadPlace {
                    dst: id,
                    src: place,
                    snapshot: false,
                });
                Ok(Operand::Local(id))
            }
            ExprKind::UnaryOp(u) => {
                let operand = self.lower_expr(&u.rhs)?;
                let id = dst(self);
                self.emit(Inst::UnaryOp {
                    dst: id,
                    op: u.op,
                    operand,
                    ty: expr.ty,
                });
                Ok(Operand::Local(id))
            }
            ExprKind::BinOp(b) => self.lower_binop(b, expr.ty, expr.span, dst_hint),
            ExprKind::Record(fields) => {
                let is_enum = matches!(
                    expr.ty.get_kind(self.store),
                    TypeKind::Composite(id) if !self.store.composite(*id).cases.is_empty()
                );
                let id = dst(self);
                if is_enum {
                    let (case, payload_expr) = &fields[0];
                    let has_payload = match expr.ty.get_kind(self.store) {
                        TypeKind::Composite(cid) => self
                            .store
                            .composite(*cid)
                            .fields
                            .iter()
                            .any(|(n, _, _)| n == case),
                        _ => false,
                    };
                    let payload = if has_payload {
                        Some(self.lower_expr(payload_expr)?)
                    } else {
                        None
                    };
                    self.emit(Inst::EnumCase {
                        dst: id,
                        ty: expr.ty,
                        case: *case,
                        payload,
                    });
                } else {
                    let mut lowered = Vec::with_capacity(fields.len());
                    for (name, field_expr) in fields {
                        lowered.push((*name, self.lower_expr(field_expr)?));
                    }
                    self.emit(Inst::Record {
                        dst: id,
                        ty: expr.ty,
                        fields: lowered,
                    });
                }
                Ok(Operand::Local(id))
            }
            ExprKind::Tuple(items) => {
                let id = dst(self);
                let mut lowered = Vec::with_capacity(items.len());
                for (i, item) in items.iter().enumerate() {
                    lowered.push((Symbol::intern(&i.to_string()), self.lower_expr(item)?));
                }
                self.emit(Inst::Record {
                    dst: id,
                    ty: expr.ty,
                    fields: lowered,
                });
                Ok(Operand::Local(id))
            }
            ExprKind::Array(items) => {
                let elem_ty = match expr.ty.get_kind(self.store) {
                    TypeKind::Composite(cid) => self
                        .store
                        .array_element(self.store.composite(*cid).name)
                        .expect("array literal must have Array<T> type"),
                    _ => unreachable!("array literal must have Array<T> type"),
                };
                let mut lowered = Vec::with_capacity(items.len());
                for item in items {
                    lowered.push(self.lower_expr(item)?);
                }
                let id = dst(self);
                self.emit(Inst::ArrayLit {
                    dst: id,
                    elem_ty,
                    ty: expr.ty,
                    items: lowered,
                    span: expr.span,
                });
                Ok(Operand::Local(id))
            }
            ExprKind::FunctionValue(name) => {
                let id = dst(self);
                self.emit(Inst::MakeFnVal {
                    dst: id,
                    ty: expr.ty,
                    func: *name,
                    span: expr.span,
                });
                Ok(Operand::Local(id))
            }
            ExprKind::ClosureValue {
                function,
                captures,
                environment,
                destructor,
            } => {
                let mut lowered = Vec::with_capacity(captures.len());
                for cap in captures {
                    lowered.push(self.lower_expr(cap)?);
                }
                let id = dst(self);
                self.emit(Inst::MakeClosure {
                    dst: id,
                    ty: expr.ty,
                    func: *function,
                    captures: lowered,
                    env_ty: *environment,
                    destructor: *destructor,
                    stack_env: None,
                    span: expr.span,
                });
                Ok(Operand::Local(id))
            }
            ExprKind::DropClosure(val) => {
                let value = self.lower_expr(val)?;
                self.emit(Inst::DropClosure {
                    value,
                    span: expr.span,
                });
                Ok(Operand::Const(Literal::Nil, expr.ty))
            }
            ExprKind::Ternary { cond, then, r#else } => {
                self.lower_ternary(expr.ty, cond, then, r#else, dst_hint)
            }
            ExprKind::Match(m) => self.lower_match(expr.ty, expr.span, m, dst_hint),
            ExprKind::Try {
                operand,
                return_ty,
                cleanup,
            } => self.lower_try(
                expr,
                operand,
                return_ty
                    .ok_or_else(|| unsupported(expr.span, "try has no resolved return type"))?,
                cleanup,
                dst_hint,
            ),
            ExprKind::Call(call) => self.lower_call(call, expr.ty, expr.span, dst_hint),
            other => Err(unsupported(
                expr.span,
                format!("Unsupported expression: {other:?}"),
            )),
        }
    }

    fn lower_binop(
        &mut self,
        b: &ast::BinOpExpr,
        ty: Type,
        span: SimpleSpan,
        dst_hint: Option<LocalId>,
    ) -> Result<Operand, Diagnostic> {
        match b.op {
            BinOp::Assign => {
                let rhs = self.lower_expr(&b.rhs)?;
                let place = self.lower_place(&b.lhs)?;
                self.emit(Inst::WritePlace {
                    dst: place,
                    src: rhs.clone(),
                });
                Ok(rhs)
            }
            BinOp::And | BinOp::Or => {
                let is_and = matches!(b.op, BinOp::And);
                let result = dst_hint.unwrap_or_else(|| self.temp(ty));
                let lhs = self.lower_expr(&b.lhs)?;
                self.emit(Inst::Assign {
                    dst: result,
                    src: lhs.clone(),
                    snapshot: false,
                });
                let rhs_bb = self.new_block();
                let merge_bb = self.new_block();
                let (then_bb, else_bb) = if is_and {
                    (rhs_bb, merge_bb)
                } else {
                    (merge_bb, rhs_bb)
                };
                self.terminate(Terminator::Branch {
                    cond: lhs,
                    then_bb,
                    else_bb,
                });
                self.switch_to(rhs_bb);
                let rhs = self.lower_expr_into(&b.rhs, Some(result))?;
                if rhs != Operand::Local(result) {
                    self.emit(Inst::Assign {
                        dst: result,
                        src: rhs,
                        snapshot: false,
                    });
                }
                self.terminate(Terminator::Jump(merge_bb));
                self.switch_to(merge_bb);
                Ok(Operand::Local(result))
            }
            ref op => Err(unsupported(
                span,
                format!("Unsupported binary operation: {op:?}"),
            )),
        }
    }

    fn lower_ternary(
        &mut self,
        ty: Type,
        cond: &Expr,
        then: &Expr,
        else_: &Expr,
        dst_hint: Option<LocalId>,
    ) -> Result<Operand, Diagnostic> {
        let nil = is_nil(ty, self.store);
        let result = (!nil).then(|| dst_hint.unwrap_or_else(|| self.temp(ty)));
        let cond_op = self.lower_expr(cond)?;
        let then_bb = self.new_block();
        let else_bb = self.new_block();
        let end_bb = self.new_block();
        self.terminate(Terminator::Branch {
            cond: cond_op,
            then_bb,
            else_bb,
        });
        for (bb, arm) in [(then_bb, then), (else_bb, else_)] {
            self.switch_to(bb);
            let op = self.lower_expr_into(arm, result)?;
            if let Some(res) = result
                && op != Operand::Local(res)
            {
                self.emit(Inst::Assign {
                    dst: res,
                    src: op,
                    snapshot: !self.produces_fresh_value(arm),
                });
            }
            self.terminate(Terminator::Jump(end_bb));
        }
        self.switch_to(end_bb);
        Ok(result
            .map(Operand::Local)
            .unwrap_or_else(|| Operand::Const(Literal::Nil, ty)))
    }

    fn lower_try(
        &mut self,
        expr: &Expr,
        operand: &Expr,
        return_ty: Type,
        cleanup: &[Stmt],
        dst_hint: Option<LocalId>,
    ) -> Result<Operand, Diagnostic> {
        let subject = self.lower_expr(operand)?;
        let subject_ty = operand.ty;
        let ok = Symbol::intern("ok");
        let err = Symbol::intern("err");
        let error_ty = subject_ty
            .get_kind(self.store)
            .composite()
            .and_then(|id| self.store.composite(id).field_type(err))
            .ok_or_else(|| unsupported(expr.span, "try has no resolved error payload"))?;
        let success = self.new_block();
        let failure = self.new_block();
        self.terminate(Terminator::Switch {
            subject: subject.clone(),
            subject_ty,
            arms: vec![(ok, success), (err, failure)],
            span: expr.span,
        });

        self.switch_to(failure);
        let error = self.temp(error_ty);
        self.emit(Inst::EnumPayload {
            dst: error,
            subject: subject.clone(),
            subject_ty,
            case: err,
            ty: error_ty,
            span: expr.span,
        });
        // Build the return value before scope cleanup, as an ordinary ret does.
        let result = self.temp(return_ty);
        self.emit(Inst::EnumCase {
            dst: result,
            ty: return_ty,
            case: err,
            payload: Some(Operand::Local(error)),
        });
        for stmt in cleanup {
            self.lower_stmt(stmt)?;
        }
        self.terminate(Terminator::Return(Some(Operand::Local(result))));

        self.switch_to(success);
        if is_nil(expr.ty, self.store) {
            return Ok(Operand::Const(Literal::Nil, expr.ty));
        }
        let dst = dst_hint.unwrap_or_else(|| self.temp(expr.ty));
        self.emit(Inst::EnumPayload {
            dst,
            subject,
            subject_ty,
            case: ok,
            ty: expr.ty,
            span: expr.span,
        });
        Ok(Operand::Local(dst))
    }

    fn lower_match(
        &mut self,
        ty: Type,
        span: SimpleSpan,
        m: &ast::MatchExpr,
        dst_hint: Option<LocalId>,
    ) -> Result<Operand, Diagnostic> {
        let subject = self.lower_expr(&m.subject)?;
        let subject_ty = m.subject.ty;
        let nil = is_nil(ty, self.store);
        let result = (!nil).then(|| dst_hint.unwrap_or_else(|| self.temp(ty)));

        let mut arm_blocks = Vec::with_capacity(m.arms.len());
        let mut switch_arms = Vec::with_capacity(m.arms.len());
        for arm in &m.arms {
            let bb = self.new_block();
            arm_blocks.push(bb);
            switch_arms.push((arm.case, bb));
        }
        let end_bb = self.new_block();
        self.terminate(Terminator::Switch {
            subject: subject.clone(),
            subject_ty,
            arms: switch_arms,
            span,
        });

        let fields = match subject_ty.get_kind(self.store) {
            TypeKind::Composite(cid) => self
                .store
                .composite(*cid)
                .fields
                .iter()
                .map(|(n, ty, _)| (*n, *ty))
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        };

        for (arm, bb) in m.arms.iter().zip(arm_blocks) {
            self.switch_to(bb);
            self.env.enter_scope();
            if let Some(binding_name) = arm.binding {
                let field_ty = fields
                    .iter()
                    .find(|(n, _)| *n == arm.case)
                    .map(|(_, ty)| *ty)
                    .ok_or_else(|| {
                        unsupported(arm.value.span, format!("Unknown case {}", arm.case))
                    })?;
                let local = self.new_local(binding_name, field_ty, false, None);
                self.emit(Inst::EnumPayload {
                    dst: local,
                    subject: subject.clone(),
                    subject_ty,
                    case: arm.case,
                    ty: field_ty,
                    span: arm.value.span,
                });
                self.env.add_symbol(binding_name, local);
            }
            let op = self.lower_expr_into(&arm.value, result)?;
            if let Some(res) = result
                && op != Operand::Local(res)
            {
                self.emit(Inst::Assign {
                    dst: res,
                    src: op,
                    snapshot: !self.produces_fresh_value(&arm.value),
                });
            }
            for cleanup in &arm.cleanup {
                self.lower_expr(cleanup)?;
            }
            self.env.exit_scope();
            self.terminate(Terminator::Jump(end_bb));
        }

        self.switch_to(end_bb);
        Ok(result
            .map(Operand::Local)
            .unwrap_or_else(|| Operand::Const(Literal::Nil, ty)))
    }

    fn eval_call_operand<'e>(
        &mut self,
        expr: &'e Expr,
        cleanups: &mut Vec<&'e [Expr]>,
    ) -> Result<Operand, Diagnostic> {
        if let ExprKind::Temporary(inner, name, cleanup) = &expr.kind {
            let local = self.new_local(*name, inner.ty, false, None);
            let op = self.lower_expr_into(inner, Some(local))?;
            if op != Operand::Local(local) {
                self.emit(Inst::Assign {
                    dst: local,
                    src: op,
                    snapshot: false,
                });
            }
            self.env.add_symbol(*name, local);
            if !cleanup.is_empty() {
                cleanups.push(cleanup);
            }
            Ok(Operand::Local(local))
        } else {
            self.lower_expr(expr)
        }
    }

    fn lower_call(
        &mut self,
        call: &ast::CallExpr,
        ret_ty: Type,
        span: SimpleSpan,
        dst_hint: Option<LocalId>,
    ) -> Result<Operand, Diagnostic> {
        let nil = is_nil(ret_ty, self.store);
        let result = (!nil).then(|| dst_hint.unwrap_or_else(|| self.temp(ret_ty)));

        // Compiler-private BufferOp calls (Array<T> internals).
        if let TypeKind::Function(f) = call.callee.ty.get_kind(self.store)
            && let Some((op, elem_ty)) = f.buffer_op
        {
            let mut cleanups = Vec::new();
            let mut args = Vec::with_capacity(call.args.len());
            for arg in &call.args {
                args.push(self.eval_call_operand(arg, &mut cleanups)?);
            }
            self.emit(Inst::BufferOp {
                dst: result,
                op,
                elem_ty,
                args,
                checked: true,
                span,
            });
            for cleanup in cleanups.into_iter().rev() {
                for dtor in cleanup {
                    self.lower_expr(dtor)?;
                }
            }
            return Ok(result
                .map(Operand::Local)
                .unwrap_or_else(|| Operand::Const(Literal::Nil, ret_ty)));
        }

        let is_indirect = matches!(call.callee.ty.get_kind(self.store), TypeKind::Callable(..));
        let func_name = if is_indirect {
            None
        } else if let ExprKind::Variable(name) = call.callee.kind {
            Some(name)
        } else {
            return Err(unsupported(
                call.callee.span,
                format!("Unsupported callee: {:?}", call.callee.kind),
            ));
        };

        let mut cleanups = Vec::new();
        let mut callee_cleanup = None;
        let indirect_callee = if is_indirect {
            let mut c = Vec::new();
            let op = self.eval_call_operand(&call.callee, &mut c)?;
            callee_cleanup = c.pop();
            Some(op)
        } else {
            None
        };

        // Direct compiler intrinsics (numeric, stdio, write_byte, test_fail).
        if let Some(name) = func_name
            && let Some(op) = Intrinsic::from_name(name.as_str())
        {
            let mut args = Vec::with_capacity(call.args.len());
            for arg in &call.args {
                args.push(self.eval_call_operand(arg, &mut cleanups)?);
            }
            self.emit(Inst::Intrinsic {
                dst: result,
                op,
                args,
                ret_ty,
                span: call.callee.span,
            });
            for cleanup in cleanups.into_iter().rev() {
                for dtor in cleanup {
                    self.lower_expr(dtor)?;
                }
            }
            return Ok(result
                .map(Operand::Local)
                .unwrap_or_else(|| Operand::Const(Literal::Nil, ret_ty)));
        }

        let signature = call
            .callee
            .ty
            .get_kind(self.store)
            .signature(call.callee.span)
            .expect("callable checked by analysis");
        let captures = call.args.len().saturating_sub(signature.params.len());
        let param_mode = |idx: usize| {
            idx.checked_sub(captures)
                .and_then(|i| signature.params.get(i))
                .map(|p| p.mode)
        };

        let mut args = Vec::with_capacity(call.args.len());
        for (index, arg) in call.args.iter().enumerate() {
            let mode = param_mode(index);
            if mode == Some(ParamMode::Mutate) {
                let place = self.lower_place(arg)?;
                args.push(CallArg::Mut(place));
                continue;
            }
            let op = self.eval_call_operand(arg, &mut cleanups)?;
            let conflict = mode == Some(ParamMode::Consume)
                && !self.produces_fresh_value(arg)
                && call.args.iter().enumerate().any(|(other_idx, other)| {
                    other_idx != index
                        && param_mode(other_idx) == Some(ParamMode::Mutate)
                        && match (self.root_local(arg), self.root_local(other)) {
                            (Some(a), Some(b)) => a == b,
                            _ => true,
                        }
                });
            let snapshot = conflict || !self.can_pass_without_snapshot(arg);
            args.push(CallArg::Val { op, snapshot });
        }

        if let Some(callee) = indirect_callee {
            self.emit(Inst::CallIndirect {
                dst: result,
                callee,
                args,
                ret_ty,
                span: call.callee.span,
            });
        } else {
            self.emit(Inst::Call {
                dst: result,
                callee: func_name.expect("direct callee"),
                args,
                ret_ty,
                span: call.callee.span,
            });
        }

        for cleanup in cleanups.into_iter().rev() {
            for dtor in cleanup {
                self.lower_expr(dtor)?;
            }
        }
        if let Some(cleanup) = callee_cleanup {
            for dtor in cleanup {
                self.lower_expr(dtor)?;
            }
        }

        Ok(result
            .map(Operand::Local)
            .unwrap_or_else(|| Operand::Const(Literal::Nil, ret_ty)))
    }
}
