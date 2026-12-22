//! Structural MIR verifier to catch lowering or optimization invariants early.
use errors::Diagnostic;

use crate::mir::*;

pub fn verify_program(program: &Program) -> Result<(), Diagnostic> {
    for func in &program.functions {
        verify_function(func)?;
    }
    Ok(())
}

pub fn verify_function(func: &Function) -> Result<(), Diagnostic> {
    let span = func.prototype.ty.span;
    let err = |msg: String| {
        Diagnostic::error(
            span,
            format!("IR verification failed in {}: {msg}", func.prototype.name),
        )
    };
    if func.blocks.is_empty() {
        return Err(err("function has no basic blocks".into()));
    }
    let n_locals = func.locals.len() as u32;
    let n_blocks = func.blocks.len() as u32;
    let check_local = |id: LocalId| {
        if id.0 >= n_locals {
            Err(err(format!("local {id} out of range (len {n_locals})")))
        } else {
            Ok(())
        }
    };
    let check_block = |id: BlockId| {
        if id.0 >= n_blocks {
            Err(err(format!("block {id} out of range (len {n_blocks})")))
        } else {
            Ok(())
        }
    };

    for &p in &func.params {
        check_local(p)?;
    }
    for block in &func.blocks {
        for inst in &block.insts {
            if let Some(dst) = inst.dst() {
                check_local(dst)?;
            }
            let mut bad = None;
            inst.for_each_local_use(|id| {
                if bad.is_none()
                    && let Err(e) = check_local(id)
                {
                    bad = Some(e);
                }
            });
            if let Some(e) = bad {
                return Err(e);
            }
        }
        let mut bad = None;
        block.term.for_each_local_use(|id| {
            if bad.is_none()
                && let Err(e) = check_local(id)
            {
                bad = Some(e);
            }
        });
        if let Some(e) = bad {
            return Err(e);
        }
        for succ in block.term.successors() {
            check_block(succ)?;
        }
    }
    Ok(())
}
