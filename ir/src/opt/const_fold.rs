//! Constant propagation, folding, branch/switch simplification, CFG cleanup, and DCE.
use std::collections::{HashMap, HashSet, VecDeque};

use syntax::{
    ast::{Literal, UnaryOp},
    ty::{BufferOp, BuiltinType, Type, TypeKind},
    type_provider::TypeStorage,
};

use crate::{cfg, mir::*};

pub fn run(program: &mut Program) {
    for func in &mut program.functions {
        for _ in 0..4 {
            let mut changed = false;
            changed |= fold_and_propagate(func, &program.store);
            changed |= simplify_cfg(func);
            changed |= eliminate_dead_insts(func);
            if !changed {
                break;
            }
        }
    }
}

fn is_primitive_scalar(ty: Type, store: &TypeStorage) -> bool {
    matches!(
        ty.get_kind(store),
        TypeKind::Builtin(
            BuiltinType::Int(64)
                | BuiltinType::Int(8)
                | BuiltinType::Bool
                | BuiltinType::Float(64)
                | BuiltinType::RawPointer
        )
    )
}

fn is_scalar_wrapper(ty: Type, store: &TypeStorage) -> bool {
    matches!(
        ty.get_kind(store),
        TypeKind::Composite(def)
            if {
                let d = def.borrow();
                d.cases.is_empty() && d.fields.len() == 1 && is_primitive_scalar(d.fields[0].1, store)
            }
    )
}

fn is_scalar_type(ty: Type, store: &TypeStorage) -> bool {
    is_primitive_scalar(ty, store) || is_scalar_wrapper(ty, store)
}

/// Compile-time size in bytes for target-independent fixed-size scalar & wrapper types.
fn const_size_of(ty: Type, store: &TypeStorage) -> Option<i64> {
    match ty.get_kind(store) {
        TypeKind::Builtin(BuiltinType::Bool | BuiltinType::Int(8)) => Some(1),
        TypeKind::Builtin(BuiltinType::Int(64) | BuiltinType::Float(64)) => Some(8),
        TypeKind::Nil => Some(0),
        TypeKind::Composite(def) => {
            let d = def.borrow();
            if d.cases.is_empty() && d.fields.len() == 1 {
                let inner = d.fields[0].1;
                drop(d);
                const_size_of(inner, store).filter(|&sz| sz > 0)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn eval_unary(op: &UnaryOp, lit: &Literal) -> Option<Literal> {
    match (op, lit) {
        (UnaryOp::Neg, Literal::Int(i)) => i.checked_neg().map(Literal::Int),
        (UnaryOp::Neg, Literal::Float(f)) => Some(Literal::Float((-f.into_inner()).into())),
        (UnaryOp::Not, Literal::Bool(b)) => Some(Literal::Bool(!b)),
        (UnaryOp::Pos, Literal::Int(i)) => Some(Literal::Int(*i)),
        (UnaryOp::Pos, Literal::Float(f)) => Some(Literal::Float(*f)),
        _ => None,
    }
}

fn eval_intrinsic(op: Intrinsic, args: &[Option<&Literal>]) -> Option<Literal> {
    use Intrinsic::*;
    match (op, args) {
        (IntAdd, [Some(Literal::Int(a)), Some(Literal::Int(b))]) => {
            Some(Literal::Int(a.wrapping_add(*b)))
        }
        (IntSub, [Some(Literal::Int(a)), Some(Literal::Int(b))]) => {
            Some(Literal::Int(a.wrapping_sub(*b)))
        }
        (IntMul, [Some(Literal::Int(a)), Some(Literal::Int(b))]) => {
            Some(Literal::Int(a.wrapping_mul(*b)))
        }
        (IntDiv, [Some(Literal::Int(a)), Some(Literal::Int(b))])
            if *b != 0 && !(*a == i64::MIN && *b == -1) =>
        {
            Some(Literal::Int(a / b))
        }
        (IntRem, [Some(Literal::Int(a)), Some(Literal::Int(b))])
            if *b != 0 && !(*a == i64::MIN && *b == -1) =>
        {
            Some(Literal::Int(a % b))
        }
        (IntAnd, [Some(Literal::Int(a)), Some(Literal::Int(b))]) => Some(Literal::Int(a & b)),
        (IntOr, [Some(Literal::Int(a)), Some(Literal::Int(b))]) => Some(Literal::Int(a | b)),
        (IntXor, [Some(Literal::Int(a)), Some(Literal::Int(b))]) => Some(Literal::Int(a ^ b)),
        (IntShl, [Some(Literal::Int(a)), Some(Literal::Int(b))]) if (0..64).contains(b) => {
            Some(Literal::Int(a.wrapping_shl(*b as u32)))
        }
        (IntShr, [Some(Literal::Int(a)), Some(Literal::Int(b))]) if (0..64).contains(b) => {
            Some(Literal::Int(a.wrapping_shr(*b as u32)))
        }
        (IntNot, [Some(Literal::Int(a))]) => Some(Literal::Int(!a)),
        (IntEq, [Some(Literal::Int(a)), Some(Literal::Int(b))]) => Some(Literal::Bool(a == b)),
        (IntNe, [Some(Literal::Int(a)), Some(Literal::Int(b))]) => Some(Literal::Bool(a != b)),
        (IntLt, [Some(Literal::Int(a)), Some(Literal::Int(b))]) => Some(Literal::Bool(a < b)),
        (IntGt, [Some(Literal::Int(a)), Some(Literal::Int(b))]) => Some(Literal::Bool(a > b)),
        (IntLe, [Some(Literal::Int(a)), Some(Literal::Int(b))]) => Some(Literal::Bool(a <= b)),
        (IntGe, [Some(Literal::Int(a)), Some(Literal::Int(b))]) => Some(Literal::Bool(a >= b)),
        (BoolEq, [Some(Literal::Bool(a)), Some(Literal::Bool(b))]) => Some(Literal::Bool(a == b)),
        (BoolNe, [Some(Literal::Bool(a)), Some(Literal::Bool(b))]) => Some(Literal::Bool(a != b)),
        _ => None,
    }
}

fn fold_and_propagate(func: &mut Function, store: &TypeStorage) -> bool {
    let mut changed = false;
    let writes = cfg::write_counts(func);

    let mut consts: HashMap<LocalId, (Literal, Type)> = HashMap::new();
    let mut aliases: HashMap<LocalId, LocalId> = HashMap::new();
    let mut enum_cases: HashMap<LocalId, symbols::interner::Symbol> = HashMap::new();

    for block in &mut func.blocks {
        for inst in &mut block.insts {
            match inst {
                Inst::BufferOp {
                    dst: Some(dst),
                    op: BufferOp::NeedsDrop,
                    elem_ty,
                    ..
                } => {
                    let dst = *dst;
                    let needs = store.requires_drop(*elem_ty);
                    let ty = func.locals[dst.index()].ty;
                    *inst = Inst::Assign {
                        dst,
                        src: Operand::Const(Literal::Bool(needs), ty),
                        snapshot: false,
                    };
                    changed = true;
                }
                Inst::BufferOp {
                    dst: Some(dst),
                    op: BufferOp::SizeOf,
                    elem_ty,
                    ..
                } => {
                    if let Some(bytes) = const_size_of(*elem_ty, store) {
                        let dst = *dst;
                        let ty = func.locals[dst.index()].ty;
                        *inst = Inst::Assign {
                            dst,
                            src: Operand::Const(Literal::Int(bytes), ty),
                            snapshot: false,
                        };
                        changed = true;
                    }
                }
                _ => {}
            }

            if let Some(dst) = inst.dst()
                && writes[dst.index()] == 1
            {
                let dst_ty = func.locals[dst.index()].ty;
                match inst {
                    Inst::Assign {
                        src: Operand::Const(lit, _),
                        ..
                    } => {
                        consts.insert(dst, (lit.clone(), dst_ty));
                    }
                    Inst::Assign {
                        src: Operand::Local(src),
                        snapshot: false,
                        ..
                    } if is_scalar_type(dst_ty, store) && writes[src.index()] == 1 => {
                        aliases.insert(dst, *src);
                    }
                    Inst::Record { fields, ty, .. }
                        if fields.len() == 1 && is_scalar_wrapper(*ty, store) =>
                    {
                        match &fields[0].1 {
                            Operand::Const(lit, _) => {
                                consts.insert(dst, (lit.clone(), dst_ty));
                            }
                            Operand::Local(src) if writes[src.index()] == 1 => {
                                aliases.insert(dst, *src);
                            }
                            _ => {}
                        }
                    }
                    Inst::ReadPlace { src, .. }
                        if src.fields.len() == 1
                            && is_scalar_wrapper(src.root_ty(&func.locals), store) =>
                    {
                        if let PlaceRoot::Local(base) = src.root
                            && writes[base.index()] == 1
                        {
                            aliases.insert(dst, base);
                        }
                    }
                    Inst::EnumCase { case, .. } => {
                        enum_cases.insert(dst, *case);
                    }
                    _ => {}
                }
            }
        }
    }

    let resolve_local = |mut id: LocalId| -> Result<LocalId, (Literal, Type)> {
        for _ in 0..16 {
            if let Some(c) = consts.get(&id) {
                return Err(c.clone());
            }
            match aliases.get(&id) {
                Some(&next) if next != id => id = next,
                _ => break,
            }
        }
        match consts.get(&id) {
            Some(c) => Err(c.clone()),
            None => Ok(id),
        }
    };

    let rewrite_op = |op: &mut Operand, locals: &[LocalDecl]| -> bool {
        if let Operand::Local(id) = *op {
            match resolve_local(id) {
                Err((lit, _)) => {
                    *op = Operand::Const(lit, locals[id.index()].ty);
                    return true;
                }
                Ok(target) if target != id => {
                    *op = Operand::Local(target);
                    return true;
                }
                _ => {}
            }
        }
        false
    };

    let locals = &func.locals;
    for block in &mut func.blocks {
        for inst in &mut block.insts {
            // Unwrap scalar wrapper ReadPlace into Assign before general operand rewriting.
            if let Inst::ReadPlace { dst, src, .. } = inst
                && src.fields.len() == 1
                && is_scalar_wrapper(src.root_ty(locals), store)
                && let PlaceRoot::Local(base) = src.root
            {
                let dst = *dst;
                let replacement = match resolve_local(base) {
                    Err((lit, _)) => Operand::Const(lit, locals[dst.index()].ty),
                    Ok(target) => Operand::Local(target),
                };
                *inst = Inst::Assign {
                    dst,
                    src: replacement,
                    snapshot: false,
                };
                changed = true;
                continue;
            }

            inst.for_each_operand_mut(|op| changed |= rewrite_op(op, locals));

            match inst {
                Inst::UnaryOp {
                    dst,
                    op,
                    operand: Operand::Const(lit, _),
                    ty,
                } => {
                    if let Some(folded) = eval_unary(op, lit) {
                        *inst = Inst::Assign {
                            dst: *dst,
                            src: Operand::Const(folded, *ty),
                            snapshot: false,
                        };
                        changed = true;
                    }
                }
                Inst::Intrinsic {
                    dst: Some(dst),
                    op,
                    args,
                    ret_ty,
                    ..
                } => {
                    let lits: Vec<Option<&Literal>> = args
                        .iter()
                        .map(|o| match o {
                            Operand::Const(lit, _) => Some(lit),
                            _ => None,
                        })
                        .collect();
                    if let Some(folded) = eval_intrinsic(*op, &lits) {
                        *inst = Inst::Assign {
                            dst: *dst,
                            src: Operand::Const(folded, *ret_ty),
                            snapshot: false,
                        };
                        changed = true;
                    }
                }
                Inst::Record { dst, ty, fields }
                    if fields.len() == 1 && is_scalar_wrapper(*ty, store) =>
                {
                    let src = fields[0].1.clone();
                    *inst = Inst::Assign {
                        dst: *dst,
                        src,
                        snapshot: false,
                    };
                    changed = true;
                }
                _ => {}
            }
        }

        block
            .term
            .for_each_operand_mut(|op| changed |= rewrite_op(op, locals));

        match &mut block.term {
            Terminator::Branch {
                cond,
                then_bb,
                else_bb,
            } => {
                if *then_bb == *else_bb {
                    block.term = Terminator::Jump(*then_bb);
                    changed = true;
                } else if let Operand::Const(Literal::Bool(b), _) = cond {
                    let target = if *b { *then_bb } else { *else_bb };
                    block.term = Terminator::Jump(target);
                    changed = true;
                }
            }
            Terminator::Switch { subject, arms, .. } => {
                if let Operand::Local(id) = subject
                    && let Some(case) = enum_cases.get(id)
                    && let Some(&(_, target)) = arms.iter().find(|(c, _)| c == case)
                {
                    block.term = Terminator::Jump(target);
                    changed = true;
                }
            }
            _ => {}
        }
    }

    changed
}

fn simplify_cfg(func: &mut Function) -> bool {
    let mut changed = false;

    // 1. Thread jumps through empty jump-only forwarding blocks.
    let mut forward = vec![None; func.blocks.len()];
    for (i, bb) in func.blocks.iter().enumerate() {
        if i > 0
            && bb.insts.is_empty()
            && let Terminator::Jump(target) = bb.term
            && target.index() != i
        {
            forward[i] = Some(target);
        }
    }
    let resolve_bb = |mut bb: BlockId| {
        for _ in 0..16 {
            if let Some(next) = forward[bb.index()] {
                bb = next;
            } else {
                break;
            }
        }
        bb
    };
    for bb in &mut func.blocks {
        bb.term.for_each_successor_mut(|t| {
            let r = resolve_bb(*t);
            if r != *t {
                *t = r;
                changed = true;
            }
        });
        if let Terminator::Branch {
            then_bb, else_bb, ..
        } = bb.term
            && then_bb == else_bb
        {
            bb.term = Terminator::Jump(then_bb);
            changed = true;
        }
    }

    // 2. Reachability from bb0.
    let mut reachable = vec![false; func.blocks.len()];
    let mut queue = VecDeque::new();
    reachable[0] = true;
    queue.push_back(BlockId(0));
    while let Some(bb) = queue.pop_front() {
        for succ in func.blocks[bb.index()].term.successors() {
            if !reachable[succ.index()] {
                reachable[succ.index()] = true;
                queue.push_back(succ);
            }
        }
    }

    // 3. Merge linear single-predecessor jump chains.
    let mut pred_count = vec![0u32; func.blocks.len()];
    for (i, bb) in func.blocks.iter().enumerate() {
        if reachable[i] {
            for succ in bb.term.successors() {
                pred_count[succ.index()] += 1;
            }
        }
    }
    for i in 0..func.blocks.len() {
        if !reachable[i] {
            continue;
        }
        while let Terminator::Jump(next) = func.blocks[i].term {
            let n = next.index();
            if n == 0 || n == i || !reachable[n] || pred_count[n] != 1 {
                break;
            }
            let mut next_insts = std::mem::take(&mut func.blocks[n].insts);
            let next_term = std::mem::replace(&mut func.blocks[n].term, Terminator::Unreachable);
            func.blocks[i].insts.append(&mut next_insts);
            func.blocks[i].term = next_term;
            reachable[n] = false;
            changed = true;
        }
    }

    // 4. Compact unreachable blocks.
    if reachable.iter().any(|&r| !r) {
        let mut remap = vec![BlockId(0); func.blocks.len()];
        let mut new_blocks = Vec::with_capacity(func.blocks.len());
        for (old_idx, bb) in func.blocks.drain(..).enumerate() {
            if reachable[old_idx] {
                remap[old_idx] = BlockId(new_blocks.len() as u32);
                new_blocks.push(bb);
            }
        }
        for bb in &mut new_blocks {
            bb.term.for_each_successor_mut(|t| *t = remap[t.index()]);
        }
        func.blocks = new_blocks;
        changed = true;
    }

    changed
}

fn eliminate_dead_insts(func: &mut Function) -> bool {
    let mut used = HashSet::new();
    for bb in &func.blocks {
        for inst in &bb.insts {
            inst.for_each_local_use(|id| {
                used.insert(id);
            });
        }
        bb.term.for_each_local_use(|id| {
            used.insert(id);
        });
    }

    let mut changed = false;
    for bb in &mut func.blocks {
        let before = bb.insts.len();
        bb.insts.retain(|inst| {
            inst.has_side_effects() || inst.dst().is_some_and(|d| used.contains(&d))
        });
        if bb.insts.len() != before {
            changed = true;
        }
    }
    changed
}
