//! Eliminate duplicate buffer checks within a single basic block.
//!
//! Inter-block elimination must prove the actual reaching index and length at
//! each access, including the induction range and any intervening mutation.
use std::collections::HashSet;

use syntax::ty::{BufferOp, TypeId};

use crate::mir::*;

pub fn run(program: &mut Program) -> bool {
    let mut changed = false;
    for func in &mut program.functions {
        changed |= eliminate_same_block_checks(func);
    }
    changed
}

fn eliminate_same_block_checks(func: &mut Function) -> bool {
    let mut changed = false;
    for bb in &mut func.blocks {
        let mut established: HashSet<(LocalId, LocalId, TypeId)> = HashSet::new();
        for inst in &mut bb.insts {
            if let Inst::BufferOp {
                op: BufferOp::Load | BufferOp::Store | BufferOp::Take,
                elem_ty,
                args,
                checked,
                ..
            } = inst
                && args.len() >= 3
                && let (Operand::Local(idx), Operand::Local(len)) = (&args[1], &args[2])
            {
                // A checked access also checks byte-offset overflow, which
                // depends on the element layout, not just index and length.
                let key = (*idx, *len, elem_ty.get_id());
                if *checked && !established.insert(key) {
                    *checked = false;
                    changed = true;
                }
            }
            inst.for_each_mutated_root(|root| {
                if let PlaceRoot::Local(id) = root {
                    established.retain(|&(i, l, _)| i != *id && l != *id);
                }
            });
        }
    }
    changed
}
