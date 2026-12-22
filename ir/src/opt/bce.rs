//! Bounds-check elimination (BCE) for redundant checks and canonical counted loops.
use std::collections::{HashMap, HashSet, VecDeque};

use syntax::{ast::Literal, ty::BufferOp};

use crate::mir::*;

pub fn run(program: &mut Program) -> bool {
    let mut changed = false;
    for func in &mut program.functions {
        changed |= eliminate_same_block_checks(func);
        changed |= eliminate_counted_loop_checks(func);
    }
    changed
}

/// Eliminate duplicate `Load`/`Store`/`Take` bounds checks on the exact same `(index, count)`
/// within a single basic block when neither local is modified in between.
fn eliminate_same_block_checks(func: &mut Function) -> bool {
    let mut changed = false;
    for bb in &mut func.blocks {
        let mut checked_pairs: HashSet<(LocalId, LocalId)> = HashSet::new();
        for inst in &mut bb.insts {
            match inst {
                Inst::BufferOp {
                    op: BufferOp::Load | BufferOp::Store | BufferOp::Take,
                    args,
                    checked,
                    ..
                } if args.len() >= 3 => {
                    if let (Operand::Local(idx), Operand::Local(len)) = (&args[1], &args[2]) {
                        if *checked && checked_pairs.contains(&(*idx, *len)) {
                            *checked = false;
                            changed = true;
                        } else if *checked {
                            checked_pairs.insert((*idx, *len));
                        }
                    }
                }
                _ => {}
            }
            // Invalidate any pair whose index or length local was overwritten.
            if let Some(dst) = inst.dst() {
                checked_pairs.retain(|&(i, l)| i != dst && l != dst);
            }
            if let Inst::WritePlace { dst, .. } = inst
                && let PlaceRoot::Local(id) = dst.root
            {
                checked_pairs.retain(|&(i, l)| i != id && l != id);
            }
            if let Inst::Call { args, .. } | Inst::CallIndirect { args, .. } = inst {
                for arg in args {
                    if let CallArg::Mut(place) = arg
                        && let PlaceRoot::Local(id) = place.root
                    {
                        checked_pairs.retain(|&(i, l)| i != id && l != id);
                    }
                }
            }
        }
    }
    changed
}

/// Identify canonical counted loops:
/// `let mut i = C (>= 0); while i < limit { ... buf[i] ... i = i + K (K > 0); }`
/// where `limit` (a local or `arr.count`) is invariant throughout the loop body.
/// Inside the loop body, `0 <= i < limit` holds, so `BufferOp::Load`/`Store` checking
/// `(i, limit)` can safely set `checked = false`.
fn eliminate_counted_loop_checks(func: &mut Function) -> bool {
    let n = func.blocks.len();
    if n < 2 {
        return false;
    }

    // Build predecessors and compute dominators (Cooper-Harvey-Kennedy iterative bitsets).
    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, bb) in func.blocks.iter().enumerate() {
        for succ in bb.term.successors() {
            preds[succ.index()].push(i);
        }
    }
    let doms = compute_dominators(n, &preds);

    // Collect single-def constants at entry/pre-headers for proving `i >= 0`.
    let mut known_nonneg_init: HashMap<LocalId, HashSet<usize>> = HashMap::new();
    for (bb_idx, bb) in func.blocks.iter().enumerate() {
        for inst in &bb.insts {
            if let Inst::Assign {
                dst,
                src: Operand::Const(Literal::Int(v), _),
                ..
            } = inst
                && *v >= 0
            {
                known_nonneg_init.entry(*dst).or_default().insert(bb_idx);
            }
        }
    }

    let mut changed = false;

    for header in 0..n {
        // Find back-edges `latch -> header` where `header` dominates `latch`.
        let latches: Vec<usize> = preds[header]
            .iter()
            .copied()
            .filter(|&p| dominates(&doms, header, p))
            .collect();
        if latches.is_empty() {
            continue;
        }
        let pre_entries: Vec<usize> = preds[header]
            .iter()
            .copied()
            .filter(|&p| !dominates(&doms, header, p))
            .collect();
        if pre_entries.len() != 1 {
            continue;
        }
        let pre_entry = pre_entries[0];

        // Header must end in `Branch { cond: Local(c), then_bb: body_bb, else_bb }`.
        let Terminator::Branch {
            cond: Operand::Local(cond_id),
            then_bb,
            else_bb,
        } = func.blocks[header].term
        else {
            continue;
        };
        let body_bb = then_bb.index();
        // Collect all blocks in the natural loop (backwards BFS from latches stopping at header).
        let mut loop_blocks: HashSet<usize> = HashSet::new();
        loop_blocks.insert(header);
        let mut work: VecDeque<usize> = VecDeque::new();
        for &latch in &latches {
            if loop_blocks.insert(latch) {
                work.push_back(latch);
            }
        }
        while let Some(b) = work.pop_front() {
            for &p in &preds[b] {
                if loop_blocks.insert(p) {
                    work.push_back(p);
                }
            }
        }
        // Only handle standard while-loop where `then_bb` is inside the loop and `else_bb` exits.
        if !loop_blocks.contains(&body_bb) || loop_blocks.contains(&else_bb.index()) {
            continue;
        }

        // Inspect header instructions for `cond = Builtin_int64_lt(idx, limit)`.
        let Some((idx_local, limit_src)) = find_header_lt(&func.blocks[header].insts, cond_id)
        else {
            continue;
        };

        // 1. Prove `idx_local` starts >= 0 in `pre_entry` (or a block dominating `pre_entry`).
        let starts_nonneg = known_nonneg_init
            .get(&idx_local)
            .is_some_and(|bbs| bbs.iter().any(|&b| dominates(&doms, b, pre_entry)));
        if !starts_nonneg {
            continue;
        }

        // 2. Verify inside `loop_blocks`:
        //    - `idx_local` is ONLY modified by `idx = idx + K` with constant `K > 0` (no overflow
        //      possible when K == 1 because header proved `idx < limit <= i64::MAX`!).
        //    - `limit_src` (either a local or `arr.count`) is completely loop-invariant!
        if !verify_loop_invariants(func, &loop_blocks, idx_local, &limit_src) {
            continue;
        }

        // 3. Eliminate bounds checks inside `loop_blocks` (excluding `header`) matching `(idx, limit)`.
        for &bb_idx in &loop_blocks {
            if bb_idx == header {
                continue;
            }
            // Track locals within `bb_idx` that are copies of `idx_local` or `limit_src`.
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
                            && let PlaceRoot::Local(id) = dst.root
                            && id == idx_local
                        {
                            // After `idx = idx + 1` in the loop body, `idx` may now equal `limit`!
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
    // Trace local aliases and field reads within the header block.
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
            Inst::Builtin {
                dst: Some(dst),
                name,
                args,
                ..
            } if *dst == cond_id && name.as_str() == "Builtin_int64_lt" => {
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

fn verify_loop_invariants(
    func: &Function,
    loop_blocks: &HashSet<usize>,
    idx_local: LocalId,
    limit_src: &LimitSource,
) -> bool {
    let mut idx_has_step = false;

    for &bb_idx in loop_blocks {
        // Track `tmp = idx + 1` in this block.
        let mut idx_plus_one: HashSet<LocalId> = HashSet::new();

        for inst in &func.blocks[bb_idx].insts {
            // Check limit invariance first.
            match limit_src {
                LimitSource::Local(limit_id) => {
                    if inst.dst() == Some(*limit_id) {
                        return false;
                    }
                    if let Inst::WritePlace { dst, .. } = inst
                        && matches!(dst.root, PlaceRoot::Local(id) if id == *limit_id)
                    {
                        return false;
                    }
                    if let Inst::Call { args, .. } | Inst::CallIndirect { args, .. } = inst
                        && args.iter().any(|a| {
                            matches!(a, CallArg::Mut(p) if matches!(p.root, PlaceRoot::Local(id) if id == *limit_id))
                        })
                    {
                        return false;
                    }
                }
                LimitSource::Field(arr, _field) => {
                    // Reject any mutation of `arr` inside the loop.
                    if inst.dst() == Some(*arr) {
                        return false;
                    }
                    if let Inst::WritePlace { dst, .. } = inst
                        && matches!(dst.root, PlaceRoot::Local(id) if id == *arr)
                    {
                        return false;
                    }
                    if let Inst::Call { args, .. } | Inst::CallIndirect { args, .. } = inst
                        && args.iter().any(|a| {
                            matches!(a, CallArg::Mut(p) if matches!(p.root, PlaceRoot::Local(id) if id == *arr))
                        })
                    {
                        return false;
                    }
                }
            }

            // Track `tmp = Builtin_int64_add(idx_local, 1)` (or `1 + idx_local`).
            if let Inst::Builtin {
                dst: Some(dst),
                name,
                args,
                ..
            } = inst
                && name.as_str() == "Builtin_int64_add"
            {
                let is_step = matches!(
                    args.as_slice(),
                    [Operand::Local(a), Operand::Const(Literal::Int(1), _)] if *a == idx_local
                ) || matches!(
                    args.as_slice(),
                    [Operand::Const(Literal::Int(1), _), Operand::Local(a)] if *a == idx_local
                );
                if is_step {
                    idx_plus_one.insert(*dst);
                }
            }

            // Any write to `idx_local` must be `idx_local = idx_plus_one`.
            match inst {
                Inst::WritePlace { dst, src }
                    if matches!(dst.root, PlaceRoot::Local(id) if id == idx_local) =>
                {
                    if let Operand::Local(v) = src
                        && idx_plus_one.contains(v)
                    {
                        idx_has_step = true;
                    } else {
                        return false;
                    }
                }
                Inst::Assign { dst, src, .. } if *dst == idx_local => {
                    if let Operand::Local(v) = src
                        && idx_plus_one.contains(v)
                    {
                        idx_has_step = true;
                    } else {
                        return false;
                    }
                }
                Inst::Call { args, .. } | Inst::CallIndirect { args, .. }
                    if args.iter().any(|a| {
                        matches!(a, CallArg::Mut(p) if matches!(p.root, PlaceRoot::Local(id) if id == idx_local))
                    }) =>
                {
                    return false;
                }
                other if other.dst() == Some(idx_local) => return false,
                _ => {}
            }
        }
    }

    idx_has_step
}

fn compute_dominators(n: usize, preds: &[Vec<usize>]) -> Vec<Vec<bool>> {
    let mut doms = vec![vec![true; n]; n];
    doms[0] = vec![false; n];
    doms[0][0] = true;

    let mut changed = true;
    while changed {
        changed = false;
        for b in 1..n {
            if preds[b].is_empty() {
                continue;
            }
            let mut new_dom = vec![true; n];
            for &p in &preds[b] {
                for i in 0..n {
                    new_dom[i] &= doms[p][i];
                }
            }
            new_dom[b] = true;
            if new_dom != doms[b] {
                doms[b] = new_dom;
                changed = true;
            }
        }
    }
    doms
}

fn dominates(doms: &[Vec<bool>], a: usize, b: usize) -> bool {
    doms[b][a]
}
