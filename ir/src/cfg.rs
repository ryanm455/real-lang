//! Shared CFG analyses (predecessors, dominators, natural loops, and local write counts).
use std::collections::{HashSet, VecDeque};

use crate::mir::*;

pub fn predecessors(func: &Function) -> Vec<Vec<usize>> {
    let mut preds = vec![Vec::new(); func.blocks.len()];
    for (i, bb) in func.blocks.iter().enumerate() {
        for succ in bb.term.successors() {
            preds[succ.index()].push(i);
        }
    }
    preds
}

/// Blocks reachable from `bb0` via CFG edges.
pub fn reachable_blocks(func: &Function) -> Vec<bool> {
    let n = func.blocks.len();
    let mut reachable = vec![false; n];
    if n == 0 {
        return reachable;
    }
    let mut queue = VecDeque::new();
    reachable[0] = true;
    queue.push_back(0usize);
    while let Some(bb) = queue.pop_front() {
        for succ in func.blocks[bb].term.successors() {
            let idx = succ.index();
            if !reachable[idx] {
                reachable[idx] = true;
                queue.push_back(idx);
            }
        }
    }
    reachable
}

/// Bitmatrix dominators: `doms[b][a]` is true iff `a` dominates `b`.
/// Unreachable blocks have an all-`false` row.
pub fn dominators(func: &Function, preds: &[Vec<usize>]) -> Vec<Vec<bool>> {
    let n = func.blocks.len();
    if n == 0 {
        return Vec::new();
    }
    let reachable = reachable_blocks(func);
    let mut doms: Vec<Vec<bool>> = (0..n).map(|b| vec![reachable[b]; n]).collect();
    doms[0] = vec![false; n];
    doms[0][0] = true;

    let mut changed = true;
    while changed {
        changed = false;
        for b in 1..n {
            if !reachable[b] {
                continue;
            }
            let mut new_dom = vec![true; n];
            let mut has_reachable_pred = false;
            for &p in &preds[b] {
                if !reachable[p] {
                    continue;
                }
                has_reachable_pred = true;
                for i in 0..n {
                    new_dom[i] &= doms[p][i];
                }
            }
            if !has_reachable_pred {
                continue;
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

pub fn dominates(doms: &[Vec<bool>], a: usize, b: usize) -> bool {
    doms[b][a]
}

/// Immediate dominator of each reachable block (`idom[0] = None`; unreachable blocks yield `None`).
pub fn immediate_dominators(doms: &[Vec<bool>]) -> Vec<Option<usize>> {
    let n = doms.len();
    let mut idom = vec![None; n];
    for b in 1..n {
        if !doms[b][b] {
            continue;
        }
        // The immediate dominator is the unique strict dominator `d` dominated by all other strict dominators of `b`.
        let strict: Vec<usize> = (0..n).filter(|&d| d != b && doms[b][d]).collect();
        idom[b] = strict
            .iter()
            .copied()
            .find(|&d| strict.iter().all(|&other| doms[d][other]));
    }
    idom
}

/// Count writes per local (values `>= 2` indicate mutated / non-SSA locals).
pub fn write_counts(func: &Function) -> Vec<u32> {
    let mut writes = vec![0u32; func.locals.len()];
    for &p in &func.params {
        writes[p.index()] += 1;
    }
    for bb in &func.blocks {
        for inst in &bb.insts {
            if let Some(dst) = inst.dst() {
                writes[dst.index()] += 1;
            }
            inst.for_each_place(|place, is_mut| {
                if is_mut && let PlaceRoot::Local(id) = place.root {
                    writes[id.index()] += 2;
                }
            });
        }
    }
    writes
}

/// Natural loop discovered from back-edges `latch -> header` where `header` dominates `latch`.
pub struct NaturalLoop {
    pub header: usize,
    pub pre_entries: Vec<usize>,
    pub latches: Vec<usize>,
    pub blocks: HashSet<usize>,
}

pub fn natural_loops(
    func: &Function,
    preds: &[Vec<usize>],
    doms: &[Vec<bool>],
) -> Vec<NaturalLoop> {
    let n = func.blocks.len();
    let mut loops = Vec::new();
    for header in 0..n {
        let latches: Vec<usize> = preds[header]
            .iter()
            .copied()
            .filter(|&p| dominates(doms, header, p))
            .collect();
        if latches.is_empty() {
            continue;
        }
        let pre_entries: Vec<usize> = preds[header]
            .iter()
            .copied()
            .filter(|&p| !dominates(doms, header, p))
            .collect();
        let mut blocks = HashSet::new();
        blocks.insert(header);
        let mut work = VecDeque::new();
        for &latch in &latches {
            if blocks.insert(latch) {
                work.push_back(latch);
            }
        }
        while let Some(b) = work.pop_front() {
            for &p in &preds[b] {
                if blocks.insert(p) {
                    work.push_back(p);
                }
            }
        }
        loops.push(NaturalLoop {
            header,
            pre_entries,
            latches,
            blocks,
        });
    }
    loops
}

/// Backward liveness analysis: returns `(live_in, live_out)` sets per basic block.
pub fn liveness(func: &Function) -> (Vec<HashSet<LocalId>>, Vec<HashSet<LocalId>>) {
    let n = func.blocks.len();
    let mut use_set: Vec<HashSet<LocalId>> = vec![HashSet::new(); n];
    let mut def_set: Vec<HashSet<LocalId>> = vec![HashSet::new(); n];

    for (i, bb) in func.blocks.iter().enumerate() {
        for inst in &bb.insts {
            inst.for_each_local_use(|id| {
                if !def_set[i].contains(&id) {
                    use_set[i].insert(id);
                }
            });
            if let Some(dst) = inst.dst() {
                def_set[i].insert(dst);
            } else if let Inst::WritePlace { dst, .. } = inst
                && dst.fields.is_empty()
                && let PlaceRoot::Local(id) = dst.root
            {
                def_set[i].insert(id);
            }
        }
        bb.term.for_each_local_use(|id| {
            if !def_set[i].contains(&id) {
                use_set[i].insert(id);
            }
        });
    }

    let mut live_in: Vec<HashSet<LocalId>> = vec![HashSet::new(); n];
    let mut live_out: Vec<HashSet<LocalId>> = vec![HashSet::new(); n];
    let mut changed = true;
    while changed {
        changed = false;
        for i in (0..n).rev() {
            let mut out = HashSet::new();
            for succ in func.blocks[i].term.successors() {
                out.extend(&live_in[succ.index()]);
            }
            let mut inp = use_set[i].clone();
            for &v in &out {
                if !def_set[i].contains(&v) {
                    inp.insert(v);
                }
            }
            if out != live_out[i] || inp != live_in[i] {
                live_out[i] = out;
                live_in[i] = inp;
                changed = true;
            }
        }
    }
    (live_in, live_out)
}
