//! Closure & function-value devirtualization and non-escaping closure stack promotion.
use std::collections::{HashMap, HashSet};

use symbols::interner::Symbol;
use syntax::{ty::Type, type_provider::TypeStorage};

use crate::mir::*;

pub fn run(program: &mut Program) -> bool {
    let mut changed = false;
    for func in &mut program.functions {
        changed |= optimize_function(func, &program.store);
    }
    changed
}

#[derive(Clone)]
enum KnownCallable {
    Fn(Symbol),
    Closure {
        def_bb: usize,
        def_inst: usize,
        func: Symbol,
        env_ty: Type,
        destructor: Symbol,
        stack_env: Option<LocalId>,
    },
}

fn optimize_function(func: &mut Function, store: &TypeStorage) -> bool {
    // Count writes per local to identify single-def SSA locals safely.
    let mut writes = vec![0u32; func.locals.len()];
    for &p in &func.params {
        writes[p.index()] += 1;
    }
    for bb in &func.blocks {
        for inst in &bb.insts {
            if let Some(dst) = inst.dst() {
                writes[dst.index()] += 1;
            }
            if let Inst::WritePlace { dst, .. } = inst
                && let PlaceRoot::Local(id) = dst.root
            {
                writes[id.index()] += 2;
            }
            if let Inst::Call { args, .. } | Inst::CallIndirect { args, .. } = inst {
                for arg in args {
                    if let CallArg::Mut(place) = arg
                        && let PlaceRoot::Local(id) = place.root
                    {
                        writes[id.index()] += 2;
                    }
                }
            }
        }
    }

    // Track single-def MakeFnVal / MakeClosure origins and Assign aliases.
    let mut origins: HashMap<LocalId, KnownCallable> = HashMap::new();
    let mut parent_alias: HashMap<LocalId, LocalId> = HashMap::new();
    let mut copied_via_rc: HashSet<LocalId> = HashSet::new();

    for (bb_idx, bb) in func.blocks.iter().enumerate() {
        for (inst_idx, inst) in bb.insts.iter().enumerate() {
            match inst {
                Inst::MakeFnVal {
                    dst, func: callee, ..
                } if writes[dst.index()] == 1 => {
                    origins.insert(*dst, KnownCallable::Fn(*callee));
                }
                Inst::MakeClosure {
                    dst,
                    func: callee,
                    env_ty,
                    destructor,
                    stack_env,
                    ..
                } if writes[dst.index()] == 1 => {
                    origins.insert(
                        *dst,
                        KnownCallable::Closure {
                            def_bb: bb_idx,
                            def_inst: inst_idx,
                            func: *callee,
                            env_ty: *env_ty,
                            destructor: *destructor,
                            stack_env: *stack_env,
                        },
                    );
                }
                Inst::Assign {
                    dst,
                    src: Operand::Local(src),
                    ..
                } if writes[dst.index()] == 1 && writes[src.index()] == 1 => {
                    parent_alias.insert(*dst, *src);
                }
                Inst::CopyValue {
                    src: Operand::Local(src),
                    ..
                } => {
                    copied_via_rc.insert(*src);
                }
                _ => {}
            }
        }
    }

    let root_of = |mut id: LocalId| -> LocalId {
        for _ in 0..16 {
            if let Some(&p) = parent_alias.get(&id) {
                if p == id {
                    break;
                }
                id = p;
            } else {
                break;
            }
        }
        id
    };

    // Group aliases by root local.
    let mut alias_groups: HashMap<LocalId, HashSet<LocalId>> = HashMap::new();
    for &root in origins.keys() {
        alias_groups.entry(root).or_default().insert(root);
    }
    for &id in parent_alias.keys() {
        let root = root_of(id);
        if origins.contains_key(&root) {
            alias_groups.entry(root).or_default().insert(id);
        }
    }

    let mut changed = false;

    // 1. Devirtualize all CallIndirect on known plain function values (`MakeFnVal`).
    for bb in &mut func.blocks {
        for inst in &mut bb.insts {
            if let Inst::CallIndirect {
                dst,
                callee: Operand::Local(id),
                args,
                ret_ty,
                span,
            } = inst
            {
                let root = root_of(*id);
                if let Some(KnownCallable::Fn(target)) = origins.get(&root) {
                    *inst = Inst::Call {
                        dst: *dst,
                        callee: *target,
                        args: std::mem::take(args),
                        ret_ty: *ret_ty,
                        span: *span,
                    };
                    changed = true;
                }
            }
        }
    }

    // 2. Escape analysis & stack promotion for single-owner non-escaping closures.
    // Collect candidate closure roots in deterministic order.
    let mut closure_roots: Vec<LocalId> = origins
        .iter()
        .filter_map(|(&id, kind)| matches!(kind, KnownCallable::Closure { .. }).then_some(id))
        .collect();
    closure_roots.sort();

    for root in closure_roots {
        let KnownCallable::Closure {
            def_bb,
            def_inst,
            func: closure_fn,
            env_ty,
            destructor,
            stack_env,
        } = origins[&root].clone()
        else {
            continue;
        };
        if stack_env.is_some() {
            continue;
        }
        let aliases = &alias_groups[&root];
        // Require no RC duplication (`CopyValue`) so the single stack slot has unambiguous lifetime.
        if aliases.iter().any(|id| copied_via_rc.contains(id)) {
            continue;
        }
        // Verify every use of any local in `aliases` is non-escaping (only CallIndirect callee,
        // Assign into another alias, or DropClosure) and there is at least one CallIndirect.
        let mut escapes = false;
        let mut has_call = false;
        let mut drop_count = 0usize;

        for bb in &func.blocks {
            for inst in &bb.insts {
                match inst {
                    Inst::MakeClosure { dst, .. } if *dst == root => {}
                    Inst::Assign {
                        dst,
                        src: Operand::Local(src),
                        ..
                    } if aliases.contains(src) => {
                        if !aliases.contains(dst) {
                            escapes = true;
                        }
                    }
                    Inst::CallIndirect { callee, args, .. } => {
                        if let Operand::Local(id) = callee
                            && aliases.contains(id)
                        {
                            has_call = true;
                        }
                        if args_mention_any(args, aliases) {
                            escapes = true;
                        }
                    }
                    Inst::DropClosure {
                        value: Operand::Local(id),
                        ..
                    } if aliases.contains(id) => {
                        drop_count += 1;
                    }
                    other => {
                        if inst_uses_any(other, aliases) {
                            escapes = true;
                        }
                    }
                }
            }
            if term_uses_any(&bb.term, aliases) {
                escapes = true;
            }
        }

        if escapes || !has_call || drop_count > 1 {
            continue;
        }

        // Promote closure environment to a local stack slot!
        let env_local = LocalId(func.locals.len() as u32);
        func.locals.push(LocalDecl {
            name: Symbol::intern("_closure_env"),
            ty: env_ty,
            mutable: false,
            param_mode: None,
        });

        if let Inst::MakeClosure { stack_env, .. } = &mut func.blocks[def_bb].insts[def_inst] {
            *stack_env = Some(env_local);
        }

        let needs_drop = store.requires_drop(env_ty);
        let nil_ty = Type::new(
            // Reuse span from env_ty; Nil return is ignored (dst: None).
            env_ty.get_id(),
            env_ty.span,
        );
        let _ = nil_ty;

        // Devirtualize all CallIndirects and replace DropClosure.
        for bb in &mut func.blocks {
            let mut new_insts = Vec::with_capacity(bb.insts.len());
            for inst in bb.insts.drain(..) {
                match inst {
                    Inst::CallIndirect {
                        dst,
                        callee: Operand::Local(id),
                        mut args,
                        ret_ty,
                        span,
                    } if aliases.contains(&id) => {
                        args.insert(
                            0,
                            CallArg::Val {
                                op: Operand::Local(env_local),
                                snapshot: false,
                            },
                        );
                        new_insts.push(Inst::Call {
                            dst,
                            callee: closure_fn,
                            args,
                            ret_ty,
                            span,
                        });
                    }
                    Inst::DropClosure {
                        value: Operand::Local(id),
                        span,
                    } if aliases.contains(&id) => {
                        if needs_drop {
                            new_insts.push(Inst::Call {
                                dst: None,
                                callee: destructor,
                                args: vec![CallArg::Val {
                                    op: Operand::Local(env_local),
                                    snapshot: false,
                                }],
                                ret_ty: func.prototype.ty,
                                span,
                            });
                        }
                    }
                    other => new_insts.push(other),
                }
            }
            bb.insts = new_insts;
        }
        changed = true;
    }

    changed
}

fn op_in(op: &Operand, set: &HashSet<LocalId>) -> bool {
    matches!(op, Operand::Local(id) if set.contains(id))
}

fn place_in(place: &Place, set: &HashSet<LocalId>) -> bool {
    matches!(place.root, PlaceRoot::Local(id) if set.contains(&id))
}

fn args_mention_any(args: &[CallArg], set: &HashSet<LocalId>) -> bool {
    args.iter().any(|arg| match arg {
        CallArg::Val { op, .. } => op_in(op, set),
        CallArg::Mut(place) => place_in(place, set),
    })
}

fn inst_uses_any(inst: &Inst, set: &HashSet<LocalId>) -> bool {
    match inst {
        Inst::Assign { src, .. }
        | Inst::CopyValue { src, .. }
        | Inst::UnaryOp { operand: src, .. }
        | Inst::DropClosure { value: src, .. }
        | Inst::EnumPayload { subject: src, .. } => op_in(src, set),
        Inst::ReadPlace { src, .. } => place_in(src, set),
        Inst::WritePlace { dst, src } => place_in(dst, set) || op_in(src, set),
        Inst::Record { fields, .. } => fields.iter().any(|(_, op)| op_in(op, set)),
        Inst::EnumCase { payload, .. } => payload.as_ref().is_some_and(|op| op_in(op, set)),
        Inst::ArrayLit { items, .. }
        | Inst::Builtin { args: items, .. }
        | Inst::BufferOp { args: items, .. } => items.iter().any(|op| op_in(op, set)),
        Inst::MakeClosure { captures, .. } => captures.iter().any(|op| op_in(op, set)),
        Inst::Call { args, .. } => args_mention_any(args, set),
        Inst::CallIndirect { callee, args, .. } => {
            op_in(callee, set) || args_mention_any(args, set)
        }
        Inst::MakeFnVal { .. } | Inst::StringLit { .. } => false,
    }
}

fn term_uses_any(term: &Terminator, set: &HashSet<LocalId>) -> bool {
    match term {
        Terminator::Branch { cond, .. } => op_in(cond, set),
        Terminator::Switch { subject, .. } => op_in(subject, set),
        Terminator::Return(Some(op)) => op_in(op, set),
        _ => false,
    }
}
