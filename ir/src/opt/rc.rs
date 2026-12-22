//! Reference-counting optimizations: dataflow `IsUnique` folding, `Retain`/`Release` cancellation,
//! and last-use `CopyValue` + drop elision.
use std::collections::{HashMap, HashSet};

use symbols::interner::Symbol;
use syntax::{
    ast::{Literal, ParamMode},
    ty::{BufferOp, Type, TypeKind},
    type_provider::TypeStorage,
};

use crate::{cfg, mir::*, opt::OptLevel};

pub fn run(program: &mut Program, level: OptLevel) -> bool {
    let stdlib_drops: HashSet<Symbol> = program
        .functions
        .iter()
        .filter(|f| {
            f.is_stdlib && {
                let name = f.prototype.name.as_str();
                name.ends_with("_drop") || name.contains("_drop_")
            }
        })
        .map(|f| f.prototype.name)
        .collect();

    let mut changed = false;
    for func in &mut program.functions {
        if level.is_optimized() {
            changed |= elide_last_use_copies(func, &program.store, &stdlib_drops);
        }
        changed |= optimize_uniqueness_and_pairs(func);
    }
    changed
}

fn is_array_type(ty: Type, store: &TypeStorage) -> bool {
    matches!(
        ty.get_kind(store),
        TypeKind::Composite(id) if {
            let d = store.composite(*id);
            d.cases.is_empty() && d.name.as_str().starts_with("Array<")
        }
    )
}

fn is_array_or_string(ty: Type, store: &TypeStorage) -> bool {
    matches!(
        ty.get_kind(store),
        TypeKind::Composite(id) if {
            let d = store.composite(*id);
            d.cases.is_empty()
                && (d.name.as_str().starts_with("Array<") || d.name.as_str() == "String")
        }
    )
}

/// Convert `CopyValue(dst, x)` followed in the same block by a drop of `x` (when `x` is dead after)
/// into a direct ownership transfer `Assign(dst, x)` and delete/fold the drop.
fn elide_last_use_copies(
    func: &mut Function,
    store: &TypeStorage,
    stdlib_drops: &HashSet<Symbol>,
) -> bool {
    let (_, live_out) = cfg::liveness(func);
    let writes = cfg::write_counts(func);
    let storage_sym = Symbol::intern("storage");
    let mut changed = false;

    for (bb_idx, bb) in func.blocks.iter_mut().enumerate() {
        let mut to_remove: HashSet<usize> = HashSet::new();
        let mut to_replace: HashMap<usize, Inst> = HashMap::new();

        for i in 0..bb.insts.len() {
            if to_remove.contains(&i) || to_replace.contains_key(&i) {
                continue;
            }
            let Inst::CopyValue {
                dst,
                src: Operand::Local(x),
                ty,
            } = bb.insts[i]
            else {
                continue;
            };
            if x == dst
                || matches!(
                    func.locals[x.index()].param_mode,
                    Some(ParamMode::Borrow | ParamMode::Mutate)
                )
            {
                continue;
            }

            let is_closure = matches!(ty.get_kind(store), TypeKind::Callable(..));
            let is_arr = is_array_type(ty, store);
            let is_arr_or_str = is_arr || is_array_or_string(ty, store);
            if !is_closure && !is_arr_or_str {
                continue;
            }

            // Track an inlined `s = x.storage` read for `Array<T>` inlined drops.
            let mut storage_local: Option<(usize, LocalId)> = None;
            let mut matched_drop: Option<(usize, Option<Inst>)> = None;

            for (j, inst) in bb.insts.iter().enumerate().skip(i + 1) {
                if to_remove.contains(&j) || to_replace.contains_key(&j) {
                    continue;
                }
                // Pattern 1: DropClosure(x)
                if is_closure
                    && matches!(inst, Inst::DropClosure { value: Operand::Local(c), .. } if *c == x)
                {
                    matched_drop = Some((j, None));
                    break;
                }
                // Pattern 2: stdlib Array/String drop call `Array<T>_drop(x)`
                if is_arr_or_str
                    && let Inst::Call {
                        dst: None,
                        callee,
                        args,
                        ..
                    } = inst
                    && stdlib_drops.contains(callee)
                    && matches!(args.as_slice(), [CallArg::Val { op: Operand::Local(a), .. }] if *a == x)
                {
                    matched_drop = Some((j, None));
                    break;
                }
                // Pattern 3a: inlined `s = x.storage`
                if is_arr
                    && storage_local.is_none()
                    && let Inst::ReadPlace {
                        dst: s,
                        src,
                        snapshot: false,
                    } = inst
                    && matches!(src.root, PlaceRoot::Local(r) if r == x)
                    && src.fields.len() == 1
                    && src.fields[0].0 == storage_sym
                {
                    storage_local = Some((j, *s));
                    continue;
                }
                // Pattern 3b: inlined `freed = Release(s)`
                if let Some((_, s)) = storage_local
                    && let Inst::BufferOp {
                        dst: rel_dst,
                        op: BufferOp::Release,
                        args,
                        ..
                    } = inst
                    && matches!(args.as_slice(), [Operand::Local(p)] if *p == s)
                {
                    if local_is_dead_after(&bb.insts, &bb.term, j, s, &live_out[bb_idx]) {
                        let rep = rel_dst.map(|d| Inst::Assign {
                            dst: d,
                            src: Operand::Const(Literal::Bool(false), func.locals[d.index()].ty),
                            snapshot: false,
                        });
                        matched_drop = Some((j, rep));
                    }
                    break;
                }

                // Abort if `x` is used/mutated, or if any intervening call/RC op could observe refcount.
                let mut touches_x = inst.dst() == Some(x);
                inst.for_each_local_use(|u| {
                    if u == x {
                        touches_x = true;
                    }
                });
                if touches_x
                    || matches!(
                        inst,
                        Inst::Call { .. }
                            | Inst::CallIndirect { .. }
                            | Inst::CopyValue { .. }
                            | Inst::MakeClosure { .. }
                            | Inst::DropClosure { .. }
                            | Inst::BufferOp {
                                op: BufferOp::IsUnique
                                    | BufferOp::Retain
                                    | BufferOp::Release
                                    | BufferOp::Free,
                                ..
                            }
                    )
                {
                    break;
                }
            }

            if let Some((drop_idx, drop_replacement)) = matched_drop
                && local_is_dead_after(&bb.insts, &bb.term, drop_idx, x, &live_out[bb_idx])
            {
                to_replace.insert(
                    i,
                    Inst::Assign {
                        dst,
                        src: Operand::Local(x),
                        snapshot: writes[x.index()] > 1,
                    },
                );
                if let Some(rep) = drop_replacement {
                    to_replace.insert(drop_idx, rep);
                } else {
                    to_remove.insert(drop_idx);
                }
            }
        }

        if !to_remove.is_empty() || !to_replace.is_empty() {
            let mut new_insts = Vec::with_capacity(bb.insts.len());
            for (idx, inst) in bb.insts.drain(..).enumerate() {
                if to_remove.contains(&idx) {
                    continue;
                }
                if let Some(rep) = to_replace.remove(&idx) {
                    new_insts.push(rep);
                } else {
                    new_insts.push(inst);
                }
            }
            bb.insts = new_insts;
            changed = true;
        }
    }

    changed
}

/// True iff `local` is never read after instruction `after_idx` in `insts` (up to any full overwrite)
/// and (if not overwritten in the block) is not in `live_out`.
fn local_is_dead_after(
    insts: &[Inst],
    term: &Terminator,
    after_idx: usize,
    local: LocalId,
    live_out: &HashSet<LocalId>,
) -> bool {
    for inst in insts.iter().skip(after_idx + 1) {
        let mut used = false;
        inst.for_each_local_use(|u| {
            if u == local {
                used = true;
            }
        });
        if used {
            return false;
        }
        if inst.dst() == Some(local) {
            return true;
        }
        if let Inst::WritePlace { dst, .. } = inst
            && dst.fields.is_empty()
            && matches!(dst.root, PlaceRoot::Local(id) if id == local)
        {
            return true;
        }
    }
    let mut term_uses = false;
    term.for_each_local_use(|u| {
        if u == local {
            term_uses = true;
        }
    });
    !term_uses && !live_out.contains(&local)
}

fn optimize_uniqueness_and_pairs(func: &mut Function) -> bool {
    let n = func.blocks.len();
    if n == 0 {
        return false;
    }
    let preds = cfg::predecessors(func);

    // Forward dataflow fixpoint for proven-unique buffer pointers at block entry/exit.
    let mut in_unique: Vec<Option<HashSet<LocalId>>> = vec![None; n];
    let mut out_unique: Vec<Option<HashSet<LocalId>>> = vec![None; n];
    let mut true_edge_unique: HashMap<(usize, usize), LocalId> = HashMap::new();
    in_unique[0] = Some(HashSet::new());

    let mut df_changed = true;
    while df_changed {
        df_changed = false;
        for bb_idx in 0..n {
            let entry = if bb_idx == 0 {
                HashSet::new()
            } else {
                let mut acc: Option<HashSet<LocalId>> = None;
                for &p in &preds[bb_idx] {
                    let Some(p_out) = &out_unique[p] else {
                        continue;
                    };
                    let mut edge_set = p_out.clone();
                    if let Some(&ptr) = true_edge_unique.get(&(p, bb_idx)) {
                        edge_set.insert(ptr);
                    }
                    acc = Some(match acc {
                        None => edge_set,
                        Some(cur) => cur.intersection(&edge_set).copied().collect(),
                    });
                }
                let Some(set) = acc else {
                    continue;
                };
                set
            };

            if in_unique[bb_idx].as_ref() == Some(&entry) && out_unique[bb_idx].is_some() {
                continue;
            }
            in_unique[bb_idx] = Some(entry.clone());

            let (exit, branch_ptr) = transfer_unique(&func.blocks[bb_idx], entry);
            if let Some((then_bb, ptr)) = branch_ptr {
                true_edge_unique.insert((bb_idx, then_bb), ptr);
            }
            if out_unique[bb_idx].as_ref() != Some(&exit) {
                out_unique[bb_idx] = Some(exit);
                df_changed = true;
            }
        }
    }

    // Rewrite `IsUnique(p)` where `p` is proven unique, then cancel intra-block Retain/Release pairs.
    let mut changed = false;
    for (bb, entry) in func.blocks.iter_mut().zip(in_unique) {
        let mut unique = entry.unwrap_or_default();
        for inst in &mut bb.insts {
            if let Inst::BufferOp {
                dst: Some(dst),
                op: BufferOp::IsUnique,
                args,
                ..
            } = inst
                && let [Operand::Local(ptr)] = args.as_slice()
                && unique.contains(ptr)
            {
                let dst = *dst;
                let ty = func.locals[dst.index()].ty;
                *inst = Inst::Assign {
                    dst,
                    src: Operand::Const(Literal::Bool(true), ty),
                    snapshot: false,
                };
                changed = true;
                continue;
            }
            step_unique(inst, &mut unique);
        }
        changed |= cancel_retain_release_pairs(&mut bb.insts, &func.locals);
    }

    changed
}

fn step_unique(inst: &Inst, unique: &mut HashSet<LocalId>) {
    match inst {
        Inst::BufferOp {
            dst: Some(dst),
            op: BufferOp::Allocate,
            ..
        } => {
            unique.insert(*dst);
        }
        Inst::BufferOp {
            op: BufferOp::Retain | BufferOp::Free,
            args,
            ..
        } => {
            if let [Operand::Local(ptr)] = args.as_slice() {
                unique.remove(ptr);
            } else {
                unique.clear();
            }
        }
        Inst::Assign {
            dst,
            src: Operand::Local(src),
            ..
        } => {
            if unique.contains(src) {
                unique.insert(*dst);
            } else {
                unique.remove(dst);
            }
        }
        Inst::Call { .. }
        | Inst::CallIndirect { .. }
        | Inst::CopyValue { .. }
        | Inst::MakeClosure { .. }
        | Inst::DropClosure { .. }
        | Inst::WritePlace { .. } => {
            unique.clear();
        }
        _ => {
            if let Some(dst) = inst.dst() {
                unique.remove(&dst);
            }
        }
    }
}

fn transfer_unique(
    bb: &Block,
    mut unique: HashSet<LocalId>,
) -> (HashSet<LocalId>, Option<(usize, LocalId)>) {
    let mut is_unique_result: HashMap<LocalId, LocalId> = HashMap::new();
    for inst in &bb.insts {
        if let Inst::BufferOp {
            dst: Some(dst),
            op: BufferOp::IsUnique,
            args,
            ..
        } = inst
            && let [Operand::Local(ptr)] = args.as_slice()
        {
            is_unique_result.insert(*dst, *ptr);
        }
        step_unique(inst, &mut unique);
    }
    let branch_ptr = if let Terminator::Branch {
        cond: Operand::Local(cond_id),
        then_bb,
        ..
    } = bb.term
    {
        is_unique_result
            .get(&cond_id)
            .map(|&ptr| (then_bb.index(), ptr))
    } else {
        None
    };
    (unique, branch_ptr)
}

fn cancel_retain_release_pairs(insts: &mut Vec<Inst>, locals: &[LocalDecl]) -> bool {
    let mut to_remove: HashSet<usize> = HashSet::new();
    let mut to_replace: HashMap<usize, Inst> = HashMap::new();

    for i in 0..insts.len() {
        if to_remove.contains(&i) {
            continue;
        }
        let Inst::BufferOp {
            op: BufferOp::Retain,
            args,
            ..
        } = &insts[i]
        else {
            continue;
        };
        let [Operand::Local(ptr)] = args.as_slice() else {
            continue;
        };
        let ptr = *ptr;

        for (j, inst) in insts.iter().enumerate().skip(i + 1) {
            if to_remove.contains(&j) || to_replace.contains_key(&j) {
                continue;
            }
            match inst {
                Inst::BufferOp {
                    dst,
                    op: BufferOp::Release,
                    args,
                    ..
                } if matches!(args.as_slice(), [Operand::Local(p)] if *p == ptr) => {
                    to_remove.insert(i);
                    if let Some(dst) = *dst {
                        let ty = locals[dst.index()].ty;
                        to_replace.insert(
                            j,
                            Inst::Assign {
                                dst,
                                src: Operand::Const(Literal::Bool(false), ty),
                                snapshot: false,
                            },
                        );
                    } else {
                        to_remove.insert(j);
                    }
                    break;
                }
                Inst::Call { .. }
                | Inst::CallIndirect { .. }
                | Inst::CopyValue { .. }
                | Inst::MakeClosure { .. }
                | Inst::DropClosure { .. }
                | Inst::BufferOp {
                    op: BufferOp::IsUnique | BufferOp::Retain | BufferOp::Release | BufferOp::Free,
                    ..
                } => break,
                other if other.dst() == Some(ptr) => break,
                Inst::WritePlace { dst, .. } if matches!(dst.root, PlaceRoot::Local(id) if id == ptr) =>
                {
                    break;
                }
                _ => {}
            }
        }
    }

    if to_remove.is_empty() && to_replace.is_empty() {
        return false;
    }

    let mut new_insts = Vec::with_capacity(insts.len());
    for (idx, inst) in insts.drain(..).enumerate() {
        if to_remove.contains(&idx) {
            continue;
        }
        if let Some(rep) = to_replace.remove(&idx) {
            new_insts.push(rep);
        } else {
            new_insts.push(inst);
        }
    }
    *insts = new_insts;
    true
}
