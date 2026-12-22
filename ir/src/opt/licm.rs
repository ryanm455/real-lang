//! Loop-Invariant Code Motion (LICM) hoisting pure, non-trapping computations and unmutated field reads.
use std::collections::HashSet;

use syntax::{ty::BufferOp, type_provider::TypeStorage};

use crate::{cfg, mir::*};

pub fn run(program: &mut Program) -> bool {
    let mut changed = false;
    for func in &mut program.functions {
        changed |= optimize_function(func, &program.store);
    }
    changed
}

fn optimize_function(func: &mut Function, store: &TypeStorage) -> bool {
    let mut changed = false;
    // Iterate up to 3 rounds so outer loops can hoist values newly hoisted from inner loops.
    for _ in 0..3 {
        if !hoist_once(func, store) {
            break;
        }
        changed = true;
    }
    changed
}

fn hoist_once(func: &mut Function, store: &TypeStorage) -> bool {
    let n = func.blocks.len();
    if n < 2 {
        return false;
    }
    let preds = cfg::predecessors(func);
    let doms = cfg::dominators(n, &preds);
    let mut loops = cfg::natural_loops(func, &preds, &doms);
    if loops.is_empty() {
        return false;
    }

    // Innermost loops first (smallest block set, tie-broken by header index for determinism).
    loops.sort_by_key(|lp| (lp.blocks.len(), lp.header));

    let writes = cfg::write_counts(func);
    let (live_in, _) = cfg::liveness(func);

    let mut any_changed = false;
    for lp in loops {
        if lp.header == 0 {
            continue;
        }
        let reachable_pre: Vec<usize> = lp
            .pre_entries
            .iter()
            .copied()
            .filter(|&p| cfg::dominates(&doms, 0, p))
            .collect();
        if reachable_pre.is_empty() {
            continue;
        }

        // Collect all locals mutated inside the loop and whether globals may be written.
        let mut loop_written: HashSet<LocalId> = HashSet::new();
        let mut loop_writes_global = false;
        let mut sorted_blocks: Vec<usize> = lp.blocks.iter().copied().collect();
        sorted_blocks.sort_unstable();

        for &bb_idx in &sorted_blocks {
            for inst in &func.blocks[bb_idx].insts {
                if let Some(dst) = inst.dst() {
                    loop_written.insert(dst);
                }
                inst.for_each_place(|place, is_mut| {
                    if is_mut {
                        match place.root {
                            PlaceRoot::Local(id) => {
                                loop_written.insert(id);
                            }
                            PlaceRoot::Global(..) => {
                                loop_writes_global = true;
                            }
                        }
                    }
                });
                if matches!(inst, Inst::Call { .. } | Inst::CallIndirect { .. }) {
                    loop_writes_global = true;
                }
            }
        }

        // Fixpoint: find invariant instructions that can be hoisted out of the loop.
        let mut hoisted: Vec<Inst> = Vec::new();
        let mut hoisted_locals: HashSet<LocalId> = HashSet::new();
        let mut removed: HashSet<(usize, usize)> = HashSet::new();

        loop {
            let mut progress = false;
            for &bb_idx in &sorted_blocks {
                for (inst_idx, inst) in func.blocks[bb_idx].insts.iter().enumerate() {
                    if removed.contains(&(bb_idx, inst_idx)) {
                        continue;
                    }
                    let Some(dst) = inst.dst() else {
                        continue;
                    };
                    if writes[dst.index()] != 1 {
                        continue;
                    }
                    if !is_hoistable_inst(
                        inst,
                        dst,
                        &func.locals,
                        store,
                        &loop_written,
                        loop_writes_global,
                    ) {
                        continue;
                    }

                    // Every operand local must be loop-invariant AND initialized before loop entry.
                    let mut all_invariant = true;
                    inst.for_each_local_use(|u| {
                        if loop_written.contains(&u)
                            || (!live_in[lp.header].contains(&u) && !hoisted_locals.contains(&u))
                        {
                            all_invariant = false;
                        }
                    });
                    if !all_invariant {
                        continue;
                    }

                    removed.insert((bb_idx, inst_idx));
                    loop_written.remove(&dst);
                    hoisted_locals.insert(dst);
                    hoisted.push(inst.clone());
                    progress = true;
                }
            }
            if !progress {
                break;
            }
        }

        if hoisted.is_empty() {
            continue;
        }

        // Strip hoisted instructions from loop blocks.
        for &bb_idx in &sorted_blocks {
            let mut idx = 0;
            func.blocks[bb_idx].insts.retain(|_| {
                let keep = !removed.contains(&(bb_idx, idx));
                idx += 1;
                keep
            });
        }

        // Insert into an existing dedicated preheader if available, else create one.
        if reachable_pre.len() == 1
            && matches!(func.blocks[reachable_pre[0]].term, Terminator::Jump(t) if t.index() == lp.header)
        {
            func.blocks[reachable_pre[0]].insts.extend(hoisted);
            any_changed = true;
        } else {
            let ph_id = BlockId(func.blocks.len() as u32);
            let header_id = BlockId(lp.header as u32);
            func.blocks.push(Block {
                insts: hoisted,
                term: Terminator::Jump(header_id),
            });
            for &p in &reachable_pre {
                func.blocks[p].term.for_each_successor_mut(|succ| {
                    if *succ == header_id {
                        *succ = ph_id;
                    }
                });
            }
            // CFG changed; return true so the outer fixpoint recomputes dominators/loops cleanly.
            return true;
        }
    }

    any_changed
}

fn is_hoistable_inst(
    inst: &Inst,
    dst: LocalId,
    locals: &[LocalDecl],
    store: &TypeStorage,
    loop_written: &HashSet<LocalId>,
    loop_writes_global: bool,
) -> bool {
    match inst {
        Inst::Intrinsic { op, .. } => op.is_pure(),
        Inst::UnaryOp { .. } => true,
        Inst::BufferOp {
            op: BufferOp::SizeOf | BufferOp::NeedsDrop,
            ..
        } => true,
        Inst::ReadPlace {
            src,
            snapshot: false,
            ..
        } if !store.requires_drop(locals[dst.index()].ty) => match src.root {
            PlaceRoot::Local(r) => !loop_written.contains(&r),
            PlaceRoot::Global(..) => !loop_writes_global,
        },
        _ => false,
    }
}
