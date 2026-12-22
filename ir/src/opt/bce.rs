//! Bounds-check elimination (BCE) for redundant checks and canonical counted loops.
use std::collections::{HashMap, HashSet};

use syntax::{ast::Literal, ty::BufferOp};

use crate::{cfg, mir::*};

pub fn run(program: &mut Program) -> bool {
    let mut changed = false;
    for func in &mut program.functions {
        changed |= eliminate_same_block_checks(func);
        changed |= eliminate_counted_loop_checks(func);
    }
    changed
}

fn eliminate_same_block_checks(func: &mut Function) -> bool {
    let mut changed = false;
    for bb in &mut func.blocks {
        let mut checked_pairs: HashSet<(LocalId, LocalId)> = HashSet::new();
        for inst in &mut bb.insts {
            if let Inst::BufferOp {
                op: BufferOp::Load | BufferOp::Store | BufferOp::Take,
                args,
                checked,
                ..
            } = inst
                && args.len() >= 3
                && let (Operand::Local(idx), Operand::Local(len)) = (&args[1], &args[2])
            {
                if *checked && checked_pairs.contains(&(*idx, *len)) {
                    *checked = false;
                    changed = true;
                } else if *checked {
                    checked_pairs.insert((*idx, *len));
                }
            }
            inst.for_each_mutated_root(|root| {
                if let PlaceRoot::Local(id) = root {
                    checked_pairs.retain(|&(i, l)| i != *id && l != *id);
                }
            });
        }
    }
    changed
}

fn eliminate_counted_loop_checks(func: &mut Function) -> bool {
    let n = func.blocks.len();
    if n < 2 {
        return false;
    }
    let preds = cfg::predecessors(func);
    let doms = cfg::dominators(func, &preds);
    let loops = cfg::natural_loops(func, &preds, &doms);

    let mut known_nonneg_init: HashMap<LocalId, HashSet<usize>> = HashMap::new();
    for (bb_idx, bb) in func.blocks.iter().enumerate() {
        for inst in &bb.insts {
            match inst {
                Inst::Assign {
                    dst,
                    src: Operand::Const(Literal::Int(v), _),
                    ..
                } if *v >= 0 => {
                    known_nonneg_init.entry(*dst).or_default().insert(bb_idx);
                }
                Inst::WritePlace {
                    dst,
                    src: Operand::Const(Literal::Int(v), _),
                } if dst.fields.is_empty()
                    && *v >= 0
                    && let PlaceRoot::Local(id) = dst.root =>
                {
                    known_nonneg_init.entry(id).or_default().insert(bb_idx);
                }
                _ => {}
            }
        }
    }

    let mut changed = false;
    for lp in &loops {
        if lp.pre_entries.len() != 1 {
            continue;
        }
        let pre_entry = lp.pre_entries[0];
        let Terminator::Branch {
            cond: Operand::Local(cond_id),
            then_bb,
            else_bb,
        } = func.blocks[lp.header].term
        else {
            continue;
        };
        if !lp.blocks.contains(&then_bb.index()) || lp.blocks.contains(&else_bb.index()) {
            continue;
        }
        let Some((idx_local, limit_src)) = find_header_lt(&func.blocks[lp.header].insts, cond_id)
        else {
            continue;
        };
        if !known_nonneg_init
            .get(&idx_local)
            .is_some_and(|bbs| bbs.iter().any(|&b| cfg::dominates(&doms, b, pre_entry)))
        {
            continue;
        }
        if !verify_loop_invariants(func, &lp.blocks, idx_local, &limit_src) {
            continue;
        }

        for &bb_idx in &lp.blocks {
            if bb_idx == lp.header {
                continue;
            }
            let mut idx_aliases: HashSet<LocalId> = HashSet::from([idx_local]);
            let mut limit_aliases: HashSet<LocalId> = HashSet::new();
            if let LimitSource::Local(l) = limit_src {
                limit_aliases.insert(l);
            }

            for inst in &mut func.blocks[bb_idx].insts {
                match inst {
                    Inst::Assign {
                        dst,
                        src: Operand::Local(src),
                        ..
                    } => {
                        if idx_aliases.contains(src) {
                            idx_aliases.insert(*dst);
                        } else {
                            idx_aliases.remove(dst);
                        }
                        if limit_aliases.contains(src) {
                            limit_aliases.insert(*dst);
                        } else {
                            limit_aliases.remove(dst);
                        }
                    }
                    Inst::ReadPlace { dst, src, .. } => {
                        if let LimitSource::Field(arr, field) = limit_src
                            && matches!(src.root, PlaceRoot::Local(r) if r == arr)
                            && src.fields.len() == 1
                            && src.fields[0].0 == field
                        {
                            limit_aliases.insert(*dst);
                        } else {
                            idx_aliases.remove(dst);
                            limit_aliases.remove(dst);
                        }
                    }
                    Inst::BufferOp {
                        op: BufferOp::Load | BufferOp::Store,
                        args,
                        checked,
                        ..
                    } if *checked && args.len() >= 3 => {
                        if let (Operand::Local(idx), Operand::Local(len)) = (&args[1], &args[2])
                            && idx_aliases.contains(idx)
                            && limit_aliases.contains(len)
                        {
                            *checked = false;
                            changed = true;
                        }
                    }
                    other => {
                        if let Some(dst) = other.dst() {
                            idx_aliases.remove(&dst);
                            limit_aliases.remove(&dst);
                        }
                        if let Inst::WritePlace { dst, .. } = other
                            && matches!(dst.root, PlaceRoot::Local(id) if id == idx_local)
                        {
                            idx_aliases.clear();
                        }
                    }
                }
            }
        }
    }
    changed
}

#[derive(Clone, Copy)]
enum LimitSource {
    Local(LocalId),
    Field(LocalId, symbols::interner::Symbol),
}

fn find_header_lt(insts: &[Inst], cond_id: LocalId) -> Option<(LocalId, LimitSource)> {
    let mut local_alias: HashMap<LocalId, LocalId> = HashMap::new();
    let mut field_read: HashMap<LocalId, (LocalId, symbols::interner::Symbol)> = HashMap::new();

    for inst in insts {
        match inst {
            Inst::Assign {
                dst,
                src: Operand::Local(src),
                ..
            } => {
                let target = local_alias.get(src).copied().unwrap_or(*src);
                local_alias.insert(*dst, target);
                if let Some(&f) = field_read.get(src) {
                    field_read.insert(*dst, f);
                }
            }
            Inst::ReadPlace { dst, src, .. }
                if src.fields.len() == 1 && matches!(src.root, PlaceRoot::Local(_)) =>
            {
                let PlaceRoot::Local(r) = src.root else {
                    unreachable!()
                };
                field_read.insert(*dst, (r, src.fields[0].0));
            }
            Inst::Intrinsic {
                dst: Some(dst),
                op: Intrinsic::IntLt,
                args,
                ..
            } if *dst == cond_id => {
                if let [Operand::Local(lhs), Operand::Local(rhs)] = args.as_slice() {
                    let idx = local_alias.get(lhs).copied().unwrap_or(*lhs);
                    let limit = if let Some(&(arr, field)) = field_read.get(rhs) {
                        LimitSource::Field(arr, field)
                    } else {
                        LimitSource::Local(local_alias.get(rhs).copied().unwrap_or(*rhs))
                    };
                    return Some((idx, limit));
                }
            }
            _ => {}
        }
    }
    None
}

fn inst_mutates(inst: &Inst, target: LocalId) -> bool {
    let mut mutated = false;
    inst.for_each_mutated_root(|root| {
        if matches!(root, PlaceRoot::Local(id) if *id == target) {
            mutated = true;
        }
    });
    mutated
}

fn verify_loop_invariants(
    func: &Function,
    loop_blocks: &HashSet<usize>,
    idx_local: LocalId,
    limit_src: &LimitSource,
) -> bool {
    let mut idx_has_step = false;
    let limit_root = match *limit_src {
        LimitSource::Local(id) | LimitSource::Field(id, _) => id,
    };

    for &bb_idx in loop_blocks {
        let mut idx_plus_one: HashSet<LocalId> = HashSet::new();
        let mut idx_aliases: HashSet<LocalId> = HashSet::from([idx_local]);

        for inst in &func.blocks[bb_idx].insts {
            if inst_mutates(inst, limit_root) {
                return false;
            }
            let step_dst = match inst {
                Inst::Intrinsic {
                    dst: Some(dst),
                    op: Intrinsic::IntAdd,
                    args,
                    ..
                } => {
                    let is_step = matches!(
                        args.as_slice(),
                        [Operand::Local(a), Operand::Const(Literal::Int(1), _)] if idx_aliases.contains(a)
                    ) || matches!(
                        args.as_slice(),
                        [Operand::Const(Literal::Int(1), _), Operand::Local(a)] if idx_aliases.contains(a)
                    );
                    is_step.then_some(*dst)
                }
                _ => None,
            };
            match inst {
                Inst::WritePlace { dst, src } if matches!(dst.root, PlaceRoot::Local(id) if id == idx_local) => {
                    if let Operand::Local(v) = src
                        && idx_plus_one.contains(v)
                    {
                        idx_has_step = true;
                        idx_aliases = HashSet::from([idx_local]);
                        idx_plus_one.clear();
                    } else {
                        return false;
                    }
                }
                Inst::Assign { dst, src, .. } if *dst == idx_local => {
                    if let Operand::Local(v) = src
                        && idx_plus_one.contains(v)
                    {
                        idx_has_step = true;
                        idx_aliases = HashSet::from([idx_local]);
                        idx_plus_one.clear();
                    } else {
                        return false;
                    }
                }
                other if inst_mutates(other, idx_local) => return false,
                Inst::Assign {
                    dst,
                    src: Operand::Local(a),
                    ..
                } => {
                    if idx_aliases.contains(a) {
                        idx_aliases.insert(*dst);
                    } else {
                        idx_aliases.remove(dst);
                    }
                    idx_plus_one.remove(dst);
                }
                other => {
                    other.for_each_mutated_root(|root| {
                        if let PlaceRoot::Local(id) = root {
                            idx_aliases.remove(id);
                            idx_plus_one.remove(id);
                        }
                    });
                    if let Some(dst) = step_dst {
                        idx_plus_one.insert(dst);
                    }
                }
            }
        }
    }

    idx_has_step
}
