//! Reference-counting optimizations: `IsUnique` dominance folding and `Retain`/`Release` pair cancellation.
use std::collections::{HashMap, HashSet};

use syntax::{ast::Literal, ty::BufferOp};

use crate::mir::*;

pub fn run(program: &mut Program) -> bool {
    let mut changed = false;
    for func in &mut program.functions {
        changed |= optimize_function(func);
    }
    changed
}

fn optimize_function(func: &mut Function) -> bool {
    let mut changed = false;

    // Build predecessor lists so we can propagate proven-unique pointers into single-pred blocks.
    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); func.blocks.len()];
    for (i, bb) in func.blocks.iter().enumerate() {
        for succ in bb.term.successors() {
            preds[succ.index()].push(i);
        }
    }

    // Track pointers proven unique at the end of each block (and via IsUnique true-branch).
    let mut out_unique: Vec<HashSet<LocalId>> = vec![HashSet::new(); func.blocks.len()];
    let mut true_branch_unique: HashMap<(usize, usize), LocalId> = HashMap::new();

    for bb_idx in 0..func.blocks.len() {
        // Seed proven-unique set if this block has a single predecessor already processed.
        let mut unique = HashSet::new();
        if preds[bb_idx].len() == 1 {
            let p = preds[bb_idx][0];
            if p < bb_idx {
                unique = out_unique[p].clone();
                if let Some(&ptr) = true_branch_unique.get(&(p, bb_idx)) {
                    unique.insert(ptr);
                }
            }
        }

        // Map local -> pointer tested by `IsUnique(ptr)` in this block.
        let mut is_unique_result: HashMap<LocalId, LocalId> = HashMap::new();

        // 1. Fold `IsUnique(p)` when `p` is already proven unique.
        for inst in &mut func.blocks[bb_idx].insts {
            match inst {
                Inst::BufferOp {
                    dst: Some(dst),
                    op: BufferOp::Allocate,
                    ..
                } => {
                    unique.insert(*dst);
                }
                Inst::BufferOp {
                    dst: Some(dst),
                    op: BufferOp::IsUnique,
                    args,
                    ..
                } => {
                    if let [Operand::Local(ptr)] = args.as_slice() {
                        if unique.contains(ptr) {
                            let dst = *dst;
                            let ty = func.locals[dst.index()].ty;
                            *inst = Inst::Assign {
                                dst,
                                src: Operand::Const(Literal::Bool(true), ty),
                                snapshot: false,
                            };
                            changed = true;
                        } else {
                            is_unique_result.insert(*dst, *ptr);
                        }
                    }
                }
                Inst::BufferOp {
                    op: BufferOp::Retain,
                    args,
                    ..
                } => {
                    if let [Operand::Local(ptr)] = args.as_slice() {
                        unique.remove(ptr);
                    } else {
                        unique.clear();
                    }
                }
                Inst::BufferOp {
                    op: BufferOp::Free,
                    args,
                    ..
                } => {
                    if let [Operand::Local(ptr)] = args.as_slice() {
                        unique.remove(ptr);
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
                // Any call, copy, or escape may alias a buffer pointer.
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

        if let Terminator::Branch {
            cond: Operand::Local(cond_id),
            then_bb,
            ..
        } = func.blocks[bb_idx].term
            && let Some(&ptr) = is_unique_result.get(&cond_id)
        {
            true_branch_unique.insert((bb_idx, then_bb.index()), ptr);
        }
        out_unique[bb_idx] = unique;

        // 2. Cancel redundant adjacent/non-interfering `Retain(p)` + `Release(p)` pairs in block.
        changed |= cancel_retain_release_pairs(&mut func.blocks[bb_idx].insts, &func.locals);
    }

    changed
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

        // Scan forward for a matching `Release(ptr)` with no intervening observer of refcounts.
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
                    // Since Retain bumped rc to >= 2 (or was a no-op on immortal), Release
                    // cannot drop rc to 0; cancel both and yield `false` for Release!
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
                // Any call, RC op, or overwrite of `ptr` blocks cancellation.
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
