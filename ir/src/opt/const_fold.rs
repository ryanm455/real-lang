//! Constant propagation, folding, branch/switch simplification, CFG cleanup, and DCE.
use std::collections::{HashMap, HashSet};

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
            changed |= propagate_block_copies(func, &program.store);
            changed |= simplify_cfg(func);
            changed |= eliminate_dead_insts(func);
            if !changed {
                break;
            }
        }
    }
}

/// Promote globals used only inside `main` whose full initialization dominates every
/// read into locals of `main`.
pub fn promote_main_globals(program: &mut Program) -> bool {
    if program.globals.is_empty() {
        return false;
    }
    let Some(main_idx) = program
        .functions
        .iter()
        .position(|f| f.prototype.name.as_str() == "main")
    else {
        return false;
    };
    if program.functions[main_idx].blocks.is_empty() {
        return false;
    }

    let mut shared_globals: HashSet<symbols::interner::Symbol> = HashSet::new();
    for (idx, func) in program.functions.iter().enumerate() {
        if idx == main_idx {
            continue;
        }
        for bb in &func.blocks {
            for inst in &bb.insts {
                inst.for_each_operand(|op| {
                    if let Operand::Global(name, _) = op {
                        shared_globals.insert(*name);
                    }
                });
                inst.for_each_place(|place, _| {
                    if let PlaceRoot::Global(name, _) = place.root {
                        shared_globals.insert(name);
                    }
                });
            }
            bb.term.for_each_operand(|op| {
                if let Operand::Global(name, _) = op {
                    shared_globals.insert(*name);
                }
            });
        }
    }

    let preds = cfg::predecessors(&program.functions[main_idx]);
    let doms = cfg::dominators(&program.functions[main_idx], &preds);
    let mut full_writes: HashMap<symbols::interner::Symbol, Vec<(usize, usize)>> = HashMap::new();
    let mut uses: HashMap<symbols::interner::Symbol, Vec<(usize, usize)>> = HashMap::new();

    for (bb_idx, bb) in program.functions[main_idx].blocks.iter().enumerate() {
        for (inst_idx, inst) in bb.insts.iter().enumerate() {
            inst.for_each_operand(|op| {
                if let Operand::Global(name, _) = op {
                    uses.entry(*name).or_default().push((bb_idx, inst_idx));
                }
            });
            inst.for_each_place(|place, is_mut| {
                if let PlaceRoot::Global(name, _) = place.root {
                    let is_full_write = matches!(inst, Inst::WritePlace { .. })
                        && is_mut
                        && place.fields.is_empty();
                    if is_full_write {
                        full_writes
                            .entry(name)
                            .or_default()
                            .push((bb_idx, inst_idx));
                    } else {
                        uses.entry(name).or_default().push((bb_idx, inst_idx));
                    }
                }
            });
        }
        bb.term.for_each_operand(|op| {
            if let Operand::Global(name, _) = op {
                uses.entry(*name).or_default().push((bb_idx, usize::MAX));
            }
        });
    }

    let init_dominates_uses = |name: symbols::interner::Symbol| -> bool {
        let Some(defs) = full_writes.get(&name) else {
            return false;
        };
        let Some(read_list) = uses.get(&name) else {
            return true;
        };
        defs.iter().any(|&(def_bb, def_pos)| {
            read_list.iter().all(|&(use_bb, use_pos)| {
                (use_bb == def_bb && use_pos > def_pos)
                    || (use_bb != def_bb && cfg::dominates(&doms, def_bb, use_bb))
            })
        })
    };

    let main_fn = &mut program.functions[main_idx];
    let mut promoted: HashMap<symbols::interner::Symbol, LocalId> = HashMap::new();
    let mut promoted_locals: HashSet<LocalId> = HashSet::new();
    program.globals.retain(|&(name, ty)| {
        if !shared_globals.contains(&name) && init_dominates_uses(name) {
            let id = LocalId(main_fn.locals.len() as u32);
            main_fn.locals.push(LocalDecl {
                name,
                ty,
                mutable: true,
                param_mode: None,
            });
            promoted.insert(name, id);
            promoted_locals.insert(id);
            false
        } else {
            true
        }
    });

    if promoted.is_empty() {
        return false;
    }

    let rewrite_op = |op: &mut Operand| {
        if let Operand::Global(name, _) = *op
            && let Some(&id) = promoted.get(&name)
        {
            *op = Operand::Local(id);
        }
    };
    let rewrite_place = |place: &mut Place| {
        if let PlaceRoot::Global(name, _) = place.root
            && let Some(&id) = promoted.get(&name)
        {
            place.root = PlaceRoot::Local(id);
        }
    };

    for bb in &mut main_fn.blocks {
        for inst in &mut bb.insts {
            inst.for_each_operand_mut(rewrite_op);
            inst.for_each_place_mut(|place, _| rewrite_place(place));

            if let Inst::Call { args, .. } | Inst::CallIndirect { args, .. } = inst {
                let mut_locals: HashSet<LocalId> = args
                    .iter()
                    .filter_map(|arg| match arg {
                        CallArg::Mut(place) => match place.root {
                            PlaceRoot::Local(m) => Some(m),
                            PlaceRoot::Global(..) => None,
                        },
                        CallArg::Val { .. } => None,
                    })
                    .collect();
                for arg in args {
                    if let CallArg::Val {
                        op: Operand::Local(id),
                        snapshot,
                    } = arg
                        && *snapshot
                        && promoted_locals.contains(id)
                        && !mut_locals.contains(id)
                    {
                        *snapshot = false;
                    }
                }
            }
        }
        bb.term.for_each_operand_mut(rewrite_op);
    }

    true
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
        TypeKind::Composite(id)
            if {
                let d = store.composite(*id);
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
        TypeKind::Composite(id) => {
            let d = store.composite(*id);
            if d.cases.is_empty() && d.fields.len() == 1 {
                const_size_of(d.fields[0].1, store).filter(|&sz| sz > 0)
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

    let mut consts: HashMap<LocalId, Literal> = HashMap::new();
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
                        consts.insert(dst, lit.clone());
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
                                consts.insert(dst, lit.clone());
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

    let resolve_local = |mut id: LocalId| -> Result<LocalId, Literal> {
        let mut visited = None::<HashSet<LocalId>>;
        loop {
            if let Some(c) = consts.get(&id) {
                return Err(c.clone());
            }
            match aliases.get(&id) {
                Some(&next) if next != id => {
                    if !visited.get_or_insert_with(HashSet::new).insert(id) {
                        return Ok(id);
                    }
                    id = next;
                }
                _ => return Ok(id),
            }
        }
    };

    let rewrite_op = |op: &mut Operand, locals: &[LocalDecl]| -> bool {
        if let Operand::Local(id) = *op {
            match resolve_local(id) {
                Err(lit) => {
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
                    Err(lit) => Operand::Const(lit, locals[dst.index()].ty),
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

fn resolve_copy(mut id: LocalId, copies: &HashMap<LocalId, LocalId>) -> LocalId {
    let mut visited = None::<HashSet<LocalId>>;
    while let Some(&next) = copies.get(&id) {
        if next == id || !visited.get_or_insert_with(HashSet::new).insert(id) {
            break;
        }
        id = next;
    }
    id
}

fn propagate_block_copies(func: &mut Function, store: &TypeStorage) -> bool {
    let mut changed = false;
    let locals = &func.locals;

    for block in &mut func.blocks {
        let mut copies: HashMap<LocalId, LocalId> = HashMap::new();
        let mut consts: HashMap<LocalId, Literal> = HashMap::new();

        for inst in &mut block.insts {
            // Forward read-only Place roots (never WritePlace.dst or CallArg::Mut).
            if let Inst::ReadPlace { src, .. } = inst
                && let PlaceRoot::Local(id) = src.root
            {
                let target = resolve_copy(id, &copies);
                if target != id {
                    src.root = PlaceRoot::Local(target);
                    changed = true;
                }
            }

            inst.for_each_operand_mut(|op| {
                if let Operand::Local(id) = *op {
                    let target = resolve_copy(id, &copies);
                    if let Some(lit) = consts.get(&target)
                        && is_scalar_type(locals[id.index()].ty, store)
                    {
                        *op = Operand::Const(lit.clone(), locals[id.index()].ty);
                        changed = true;
                    } else if target != id {
                        *op = Operand::Local(target);
                        changed = true;
                    }
                }
            });

            inst.for_each_mutated_root(|root| {
                if let PlaceRoot::Local(m) = root {
                    copies.retain(|k, v| k != m && v != m);
                    consts.remove(m);
                }
            });

            match inst {
                Inst::Assign {
                    dst,
                    src: Operand::Local(src),
                    snapshot: false,
                } if *dst != *src => {
                    copies.insert(*dst, *src);
                }
                Inst::Assign {
                    dst,
                    src: Operand::Const(lit, _),
                    snapshot: false,
                } => {
                    consts.insert(*dst, lit.clone());
                }
                _ => {}
            }
        }

        block.term.for_each_operand_mut(|op| {
            if let Operand::Local(id) = *op {
                let target = resolve_copy(id, &copies);
                if let Some(lit) = consts.get(&target)
                    && is_scalar_type(locals[id.index()].ty, store)
                {
                    *op = Operand::Const(lit.clone(), locals[id.index()].ty);
                    changed = true;
                } else if target != id {
                    *op = Operand::Local(target);
                    changed = true;
                }
            }
        });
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
        let Some(first) = forward[bb.index()] else {
            return bb;
        };
        let mut visited = HashSet::new();
        visited.insert(bb);
        bb = first;
        while visited.insert(bb) {
            match forward[bb.index()] {
                Some(next) => bb = next,
                None => break,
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
    let mut reachable = cfg::reachable_blocks(func);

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
