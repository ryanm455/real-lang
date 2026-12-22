//! Structural MIR verifier to catch lowering or optimization invariants early.
use errors::{Diagnostic, SimpleSpan};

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
    let check_op = |op: &Operand| match op {
        Operand::Local(id) => check_local(*id),
        _ => Ok(()),
    };
    let check_place = |place: &Place| match place.root {
        PlaceRoot::Local(id) => check_local(id),
        PlaceRoot::Global(..) => Ok(()),
    };

    for &p in &func.params {
        check_local(p)?;
    }
    for block in &func.blocks {
        for inst in &block.insts {
            if let Some(dst) = inst.dst() {
                check_local(dst)?;
            }
            match inst {
                Inst::Assign { src, .. }
                | Inst::CopyValue { src, .. }
                | Inst::UnaryOp { operand: src, .. }
                | Inst::DropClosure { value: src, .. } => check_op(src)?,
                Inst::ReadPlace { src, .. } => check_place(src)?,
                Inst::WritePlace { dst, src } => {
                    check_place(dst)?;
                    check_op(src)?;
                }
                Inst::Record { fields, .. } => {
                    for (_, op) in fields {
                        check_op(op)?;
                    }
                }
                Inst::EnumCase { payload, .. } => {
                    if let Some(op) = payload {
                        check_op(op)?;
                    }
                }
                Inst::EnumPayload { subject, .. } => check_op(subject)?,
                Inst::ArrayLit { items, .. }
                | Inst::Builtin { args: items, .. }
                | Inst::BufferOp { args: items, .. } => {
                    for op in items {
                        check_op(op)?;
                    }
                }
                Inst::MakeFnVal { .. } | Inst::StringLit { .. } => {}
                Inst::MakeClosure {
                    captures,
                    stack_env,
                    ..
                } => {
                    for op in captures {
                        check_op(op)?;
                    }
                    if let Some(env) = stack_env {
                        check_local(*env)?;
                    }
                }
                Inst::Call { args, .. } => {
                    for arg in args {
                        match arg {
                            CallArg::Val { op, .. } => check_op(op)?,
                            CallArg::Mut(place) => check_place(place)?,
                        }
                    }
                }
                Inst::CallIndirect { callee, args, .. } => {
                    check_op(callee)?;
                    for arg in args {
                        match arg {
                            CallArg::Val { op, .. } => check_op(op)?,
                            CallArg::Mut(place) => check_place(place)?,
                        }
                    }
                }
            }
        }
        match &block.term {
            Terminator::Jump(bb) => check_block(*bb)?,
            Terminator::Branch {
                cond,
                then_bb,
                else_bb,
            } => {
                check_op(cond)?;
                check_block(*then_bb)?;
                check_block(*else_bb)?;
            }
            Terminator::Switch { subject, arms, .. } => {
                check_op(subject)?;
                for &(_, bb) in arms {
                    check_block(bb)?;
                }
            }
            Terminator::Return(val) => {
                if let Some(op) = val {
                    check_op(op)?;
                }
            }
            Terminator::Unreachable => {}
        }
    }
    let _ = SimpleSpan::dummy(errors::FileId::new(""));
    Ok(())
}
