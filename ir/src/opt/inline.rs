//! General multi-block CFG inliner and dead internal function pruner.
use std::collections::{HashMap, HashSet};

use symbols::interner::Symbol;
use syntax::ast::ParamMode;

use crate::mir::*;
use crate::opt::OptLevel;

const MAX_INLINE_BLOCKS: usize = 12;
const MAX_CALLER_GROWTH: usize = 450;

pub fn run(program: &mut Program, level: OptLevel) -> HashSet<Symbol> {
    let max_insts = if level.is_optimized() { 75 } else { 45 };
    let allow_closures = level.is_optimized();

    // Snapshot eligible candidate bodies by name (deterministic lookup).
    let mut candidates: HashMap<Symbol, Function> = HashMap::new();
    for func in &program.functions {
        if is_inline_candidate(func, max_insts, allow_closures) {
            candidates.insert(func.prototype.name, func.clone());
        }
    }

    let mut inlined = HashSet::new();
    if candidates.is_empty() {
        return inlined;
    }

    // Two passes let transitive wrappers (e.g. String.byte -> Array.[] -> Builtin.load,
    // or Array.append -> Array.reserve) inline cleanly without deep recursion.
    for _ in 0..2 {
        let mut any_changed = false;
        for func in &mut program.functions {
            let mut growth = 0usize;
            let caller_name = func.prototype.name;
            let mut bb_idx = 0;
            while bb_idx < func.blocks.len() && growth < MAX_CALLER_GROWTH {
                let Some(call_pos) =
                    find_inlineable_call(&func.blocks[bb_idx].insts, caller_name, &candidates)
                else {
                    bb_idx += 1;
                    continue;
                };
                let Inst::Call { callee, .. } = func.blocks[bb_idx].insts[call_pos] else {
                    unreachable!()
                };
                let callee_fn = &candidates[&callee];
                let callee_cost: usize = callee_fn.blocks.iter().map(|b| b.insts.len()).sum();
                if growth + callee_cost > MAX_CALLER_GROWTH && growth > 0 {
                    bb_idx += 1;
                    continue;
                }
                inline_call_site(func, BlockId(bb_idx as u32), call_pos, callee_fn);
                inlined.insert(callee);
                growth += callee_cost.max(1);
                any_changed = true;
                // Stay on `bb_idx` or advance: the call site was split so `bb_idx` now ends
                // in Jump(callee_entry), so advancing to `bb_idx + 1` visits the rest cleanly.
                bb_idx += 1;
            }
        }
        if !any_changed {
            break;
        }
        // Refresh candidate snapshots after first round for transitive inlining.
        for func in &program.functions {
            if let std::collections::hash_map::Entry::Occupied(mut e) =
                candidates.entry(func.prototype.name)
            {
                if is_inline_candidate(func, max_insts, allow_closures) {
                    e.insert(func.clone());
                } else {
                    e.remove();
                }
            }
        }
    }

    inlined
}

fn is_inline_candidate(func: &Function, max_insts: usize, allow_closures: bool) -> bool {
    if func.prototype.is_extern || func.prototype.name.as_str() == "main" {
        return false;
    }
    if func.blocks.len() > MAX_INLINE_BLOCKS {
        return false;
    }
    let mut inst_count = 0usize;
    for bb in &func.blocks {
        inst_count += bb.insts.len();
        if inst_count > max_insts {
            return false;
        }
        for inst in &bb.insts {
            match inst {
                // Skip direct self-recursion.
                Inst::Call { callee, .. } if *callee == func.prototype.name => return false,
                Inst::MakeClosure {
                    stack_env: None, ..
                } if !allow_closures => return false,
                _ => {}
            }
        }
    }
    true
}

fn find_inlineable_call(
    insts: &[Inst],
    caller_name: Symbol,
    candidates: &HashMap<Symbol, Function>,
) -> Option<usize> {
    insts.iter().position(|inst| {
        if let Inst::Call { callee, args, .. } = inst
            && *callee != caller_name
            && let Some(cand) = candidates.get(callee)
            && args.len() == cand.params.len()
        {
            // Verify every Mutate parameter matches a CallArg::Mut and vice versa.
            cand.prototype
                .params
                .iter()
                .zip(args)
                .all(|(p, a)| (p.mode == ParamMode::Mutate) == matches!(a, CallArg::Mut(_)))
        } else {
            false
        }
    })
}

fn inline_call_site(caller: &mut Function, call_bb: BlockId, call_pos: usize, callee: &Function) {
    // Split `call_bb` into prefix (before `call_pos`), the call itself, and `cont_bb` (after `call_pos`).
    let mut tail_insts = caller.blocks[call_bb.index()].insts.split_off(call_pos);
    let call_inst = tail_insts.remove(0);
    let orig_term = std::mem::replace(
        &mut caller.blocks[call_bb.index()].term,
        Terminator::Unreachable,
    );
    let Inst::Call {
        dst: call_dst,
        args: call_args,
        ..
    } = call_inst
    else {
        unreachable!()
    };

    let cont_bb = BlockId(caller.blocks.len() as u32);
    caller.blocks.push(Block {
        insts: tail_insts,
        term: orig_term,
    });

    // Map callee locals -> fresh caller locals (or caller Places for `ParamMode::Mutate` params).
    let mut local_map: Vec<Option<LocalId>> = vec![None; callee.locals.len()];
    let mut mut_map: HashMap<LocalId, Place> = HashMap::new();

    for ((&callee_param, proto_param), arg) in callee
        .params
        .iter()
        .zip(&callee.prototype.params)
        .zip(call_args)
    {
        match (proto_param.mode, arg) {
            (ParamMode::Mutate, CallArg::Mut(place)) => {
                mut_map.insert(callee_param, place);
            }
            (_, CallArg::Val { op, snapshot }) => {
                let decl = &callee.locals[callee_param.index()];
                let fresh = LocalId(caller.locals.len() as u32);
                caller.locals.push(LocalDecl {
                    name: decl.name,
                    ty: decl.ty,
                    mutable: false,
                    param_mode: None,
                });
                caller.blocks[call_bb.index()].insts.push(Inst::Assign {
                    dst: fresh,
                    src: op,
                    snapshot,
                });
                local_map[callee_param.index()] = Some(fresh);
            }
            _ => unreachable!("verified param/arg mode compatibility"),
        }
    }

    for (i, decl) in callee.locals.iter().enumerate() {
        if local_map[i].is_some() || mut_map.contains_key(&LocalId(i as u32)) {
            continue;
        }
        let fresh = LocalId(caller.locals.len() as u32);
        caller.locals.push(LocalDecl {
            name: decl.name,
            ty: decl.ty,
            mutable: decl.mutable,
            param_mode: None,
        });
        local_map[i] = Some(fresh);
    }

    // Allocate caller blocks for every callee block.
    let base_bb = caller.blocks.len() as u32;
    let map_bb = |bb: BlockId| BlockId(base_bb + bb.0);
    for _ in 0..callee.blocks.len() {
        caller.blocks.push(Block {
            insts: Vec::new(),
            term: Terminator::Unreachable,
        });
    }

    caller.blocks[call_bb.index()].term = Terminator::Jump(map_bb(BlockId(0)));

    // Copy and remap each callee block.
    for (i, src_bb) in callee.blocks.iter().enumerate() {
        let dst_bb = map_bb(BlockId(i as u32));
        let mut out_insts = Vec::with_capacity(src_bb.insts.len());

        for inst in &src_bb.insts {
            remap_inst(
                inst,
                &local_map,
                &mut_map,
                &mut caller.locals,
                &mut out_insts,
            );
        }

        let term = match &src_bb.term {
            Terminator::Jump(t) => Terminator::Jump(map_bb(*t)),
            Terminator::Branch {
                cond,
                then_bb,
                else_bb,
            } => {
                let cond = remap_op(
                    cond,
                    &local_map,
                    &mut_map,
                    &mut caller.locals,
                    &mut out_insts,
                );
                Terminator::Branch {
                    cond,
                    then_bb: map_bb(*then_bb),
                    else_bb: map_bb(*else_bb),
                }
            }
            Terminator::Switch {
                subject,
                subject_ty,
                arms,
                span,
            } => {
                let subject = remap_op(
                    subject,
                    &local_map,
                    &mut_map,
                    &mut caller.locals,
                    &mut out_insts,
                );
                Terminator::Switch {
                    subject,
                    subject_ty: *subject_ty,
                    arms: arms.iter().map(|&(c, bb)| (c, map_bb(bb))).collect(),
                    span: *span,
                }
            }
            Terminator::Return(val) => {
                if let (Some(dst), Some(op)) = (call_dst, val) {
                    let src =
                        remap_op(op, &local_map, &mut_map, &mut caller.locals, &mut out_insts);
                    let snapshot = matches!(src, Operand::Global(..));
                    out_insts.push(Inst::Assign { dst, src, snapshot });
                }
                Terminator::Jump(cont_bb)
            }
            Terminator::Unreachable => Terminator::Unreachable,
        };

        caller.blocks[dst_bb.index()] = Block {
            insts: out_insts,
            term,
        };
    }
}

fn remap_place(
    place: &Place,
    local_map: &[Option<LocalId>],
    mut_map: &HashMap<LocalId, Place>,
) -> Place {
    match place.root {
        PlaceRoot::Global(name, ty) => Place {
            root: PlaceRoot::Global(name, ty),
            fields: place.fields.clone(),
            ty: place.ty,
            span: place.span,
        },
        PlaceRoot::Local(id) => {
            if let Some(caller_place) = mut_map.get(&id) {
                let mut combined = caller_place.fields.clone();
                combined.extend_from_slice(&place.fields);
                Place {
                    root: caller_place.root.clone(),
                    fields: combined,
                    ty: place.ty,
                    span: place.span,
                }
            } else {
                Place {
                    root: PlaceRoot::Local(local_map[id.index()].expect("mapped local")),
                    fields: place.fields.clone(),
                    ty: place.ty,
                    span: place.span,
                }
            }
        }
    }
}

fn remap_op(
    op: &Operand,
    local_map: &[Option<LocalId>],
    mut_map: &HashMap<LocalId, Place>,
    caller_locals: &mut Vec<LocalDecl>,
    out: &mut Vec<Inst>,
) -> Operand {
    match op {
        Operand::Const(lit, ty) => Operand::Const(lit.clone(), *ty),
        Operand::Global(name, ty) => Operand::Global(*name, *ty),
        Operand::Local(id) => {
            if let Some(caller_place) = mut_map.get(id) {
                if caller_place.fields.is_empty() {
                    match caller_place.root {
                        PlaceRoot::Local(cid) => return Operand::Local(cid),
                        PlaceRoot::Global(name, ty) => return Operand::Global(name, ty),
                    }
                }
                let tmp = LocalId(caller_locals.len() as u32);
                caller_locals.push(LocalDecl {
                    name: Symbol::intern("_mut_read"),
                    ty: caller_place.ty,
                    mutable: false,
                    param_mode: None,
                });
                out.push(Inst::ReadPlace {
                    dst: tmp,
                    src: caller_place.clone(),
                    snapshot: false,
                });
                Operand::Local(tmp)
            } else {
                Operand::Local(local_map[id.index()].expect("mapped local"))
            }
        }
    }
}

fn remap_inst(
    inst: &Inst,
    local_map: &[Option<LocalId>],
    mut_map: &HashMap<LocalId, Place>,
    caller_locals: &mut Vec<LocalDecl>,
    out: &mut Vec<Inst>,
) {
    let map_dst = |id: LocalId| local_map[id.index()].expect("non-mut dst local");
    let mapped = match inst {
        Inst::Assign { dst, src, snapshot } => {
            let src = remap_op(src, local_map, mut_map, caller_locals, out);
            if let Some(place) = mut_map.get(dst) {
                Inst::WritePlace {
                    dst: place.clone(),
                    src,
                }
            } else {
                Inst::Assign {
                    dst: map_dst(*dst),
                    src,
                    snapshot: *snapshot,
                }
            }
        }
        Inst::ReadPlace { dst, src, snapshot } => {
            let src = remap_place(src, local_map, mut_map);
            Inst::ReadPlace {
                dst: map_dst(*dst),
                src,
                snapshot: *snapshot,
            }
        }
        Inst::WritePlace { dst, src } => {
            let src = remap_op(src, local_map, mut_map, caller_locals, out);
            let dst = remap_place(dst, local_map, mut_map);
            Inst::WritePlace { dst, src }
        }
        Inst::CopyValue { dst, src, ty } => {
            let src = remap_op(src, local_map, mut_map, caller_locals, out);
            Inst::CopyValue {
                dst: map_dst(*dst),
                src,
                ty: *ty,
            }
        }
        Inst::UnaryOp {
            dst,
            op,
            operand,
            ty,
        } => {
            let operand = remap_op(operand, local_map, mut_map, caller_locals, out);
            Inst::UnaryOp {
                dst: map_dst(*dst),
                op: op.clone(),
                operand,
                ty: *ty,
            }
        }
        Inst::Record { dst, ty, fields } => {
            let fields = fields
                .iter()
                .map(|(n, op)| (*n, remap_op(op, local_map, mut_map, caller_locals, out)))
                .collect();
            Inst::Record {
                dst: map_dst(*dst),
                ty: *ty,
                fields,
            }
        }
        Inst::EnumCase {
            dst,
            ty,
            case,
            payload,
        } => {
            let payload = payload
                .as_ref()
                .map(|op| remap_op(op, local_map, mut_map, caller_locals, out));
            Inst::EnumCase {
                dst: map_dst(*dst),
                ty: *ty,
                case: *case,
                payload,
            }
        }
        Inst::EnumPayload {
            dst,
            subject,
            subject_ty,
            case,
            ty,
            span,
        } => {
            let subject = remap_op(subject, local_map, mut_map, caller_locals, out);
            Inst::EnumPayload {
                dst: map_dst(*dst),
                subject,
                subject_ty: *subject_ty,
                case: *case,
                ty: *ty,
                span: *span,
            }
        }
        Inst::ArrayLit {
            dst,
            elem_ty,
            ty,
            items,
            span,
        } => {
            let items = items
                .iter()
                .map(|op| remap_op(op, local_map, mut_map, caller_locals, out))
                .collect();
            Inst::ArrayLit {
                dst: map_dst(*dst),
                elem_ty: *elem_ty,
                ty: *ty,
                items,
                span: *span,
            }
        }
        Inst::StringLit {
            dst,
            ty,
            bytes,
            span,
        } => Inst::StringLit {
            dst: map_dst(*dst),
            ty: *ty,
            bytes: bytes.clone(),
            span: *span,
        },
        Inst::MakeFnVal {
            dst,
            ty,
            func,
            span,
        } => Inst::MakeFnVal {
            dst: map_dst(*dst),
            ty: *ty,
            func: *func,
            span: *span,
        },
        Inst::MakeClosure {
            dst,
            ty,
            func,
            captures,
            env_ty,
            destructor,
            stack_env,
            span,
        } => {
            let captures = captures
                .iter()
                .map(|op| remap_op(op, local_map, mut_map, caller_locals, out))
                .collect();
            Inst::MakeClosure {
                dst: map_dst(*dst),
                ty: *ty,
                func: *func,
                captures,
                env_ty: *env_ty,
                destructor: *destructor,
                stack_env: stack_env.map(map_dst),
                span: *span,
            }
        }
        Inst::DropClosure { value, span } => {
            let value = remap_op(value, local_map, mut_map, caller_locals, out);
            Inst::DropClosure { value, span: *span }
        }
        Inst::Call {
            dst,
            callee,
            args,
            ret_ty,
            span,
        } => {
            let args = args
                .iter()
                .map(|arg| match arg {
                    CallArg::Val { op, snapshot } => CallArg::Val {
                        op: remap_op(op, local_map, mut_map, caller_locals, out),
                        snapshot: *snapshot,
                    },
                    CallArg::Mut(place) => CallArg::Mut(remap_place(place, local_map, mut_map)),
                })
                .collect();
            Inst::Call {
                dst: dst.map(map_dst),
                callee: *callee,
                args,
                ret_ty: *ret_ty,
                span: *span,
            }
        }
        Inst::CallIndirect {
            dst,
            callee,
            args,
            ret_ty,
            span,
        } => {
            let callee = remap_op(callee, local_map, mut_map, caller_locals, out);
            let args = args
                .iter()
                .map(|arg| match arg {
                    CallArg::Val { op, snapshot } => CallArg::Val {
                        op: remap_op(op, local_map, mut_map, caller_locals, out),
                        snapshot: *snapshot,
                    },
                    CallArg::Mut(place) => CallArg::Mut(remap_place(place, local_map, mut_map)),
                })
                .collect();
            Inst::CallIndirect {
                dst: dst.map(map_dst),
                callee,
                args,
                ret_ty: *ret_ty,
                span: *span,
            }
        }
        Inst::Builtin {
            dst,
            name,
            args,
            ret_ty,
            span,
        } => {
            let args = args
                .iter()
                .map(|op| remap_op(op, local_map, mut_map, caller_locals, out))
                .collect();
            Inst::Builtin {
                dst: dst.map(map_dst),
                name: *name,
                args,
                ret_ty: *ret_ty,
                span: *span,
            }
        }
        Inst::BufferOp {
            dst,
            op,
            elem_ty,
            args,
            checked,
            span,
        } => {
            let args = args
                .iter()
                .map(|a| remap_op(a, local_map, mut_map, caller_locals, out))
                .collect();
            Inst::BufferOp {
                dst: dst.map(map_dst),
                op: *op,
                elem_ty: *elem_ty,
                args,
                checked: *checked,
                span: *span,
            }
        }
    };
    out.push(mapped);
}

/// Prune unreachable stdlib and fully-inlined functions while preserving uncalled user
/// functions so codegen still validates their layouts (e.g. infinite-size structs).
pub fn prune_dead_functions(program: &mut Program, inlined: &HashSet<Symbol>) {
    let mut fn_map = HashMap::new();
    for (idx, func) in program.functions.iter().enumerate() {
        fn_map.insert(func.prototype.name, idx);
    }

    let mut reachable = HashSet::new();
    let mut worklist = Vec::new();
    for (idx, func) in program.functions.iter().enumerate() {
        let keep_root = func.prototype.is_extern
            || func.prototype.name.as_str() == "main"
            || (!func.is_stdlib && !inlined.contains(&func.prototype.name));
        if keep_root && reachable.insert(func.prototype.name) {
            worklist.push(idx);
        }
    }

    let mark = |name: Symbol,
                fn_map: &HashMap<Symbol, usize>,
                reachable: &mut HashSet<Symbol>,
                worklist: &mut Vec<usize>| {
        if let Some(&idx) = fn_map.get(&name)
            && reachable.insert(name)
        {
            worklist.push(idx);
        }
    };

    while let Some(idx) = worklist.pop() {
        for bb in &program.functions[idx].blocks {
            for inst in &bb.insts {
                match inst {
                    Inst::Call { callee, .. } => {
                        mark(*callee, &fn_map, &mut reachable, &mut worklist);
                    }
                    Inst::MakeFnVal { func, .. } => {
                        mark(*func, &fn_map, &mut reachable, &mut worklist);
                    }
                    Inst::MakeClosure {
                        func, destructor, ..
                    } => {
                        mark(*func, &fn_map, &mut reachable, &mut worklist);
                        mark(*destructor, &fn_map, &mut reachable, &mut worklist);
                    }
                    _ => {}
                }
            }
        }
    }

    program
        .functions
        .retain(|f| reachable.contains(&f.prototype.name));
}
