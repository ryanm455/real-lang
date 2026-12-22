//! Constant propagation, folding, branch/switch simplification, CFG cleanup, and DCE.
use std::collections::{HashMap, HashSet, VecDeque};

use syntax::{
    ast::{Literal, UnaryOp},
    ty::{BufferOp, BuiltinType, Type, TypeKind},
    type_provider::TypeStorage,
};

use crate::mir::*;

pub fn run(program: &mut Program) {
    for func in &mut program.functions {
        for _ in 0..4 {
            let mut changed = false;
            changed |= fold_and_propagate(func, &program.store);
            changed |= simplify_cfg(func);
            changed |= eliminate_dead_insts(func);
            if !changed {
                break;
            }
        }
    }
}

fn is_scalar_wrapper(ty: Type, store: &TypeStorage) -> bool {
    match ty.get_kind(store) {
        TypeKind::Composite(def) => {
            let d = def.borrow();
            d.cases.is_empty() && d.fields.len() == 1 && is_primitive_scalar(d.fields[0].1, store)
        }
        _ => false,
    }
}

fn is_primitive_scalar(ty: Type, store: &TypeStorage) -> bool {
    matches!(
        ty.get_kind(store),
        TypeKind::Builtin(
            BuiltinType::Int(64)
                | BuiltinType::Int(8)
                | BuiltinType::Bool
                | BuiltinType::Float(64)
                | BuiltinType::RawPointer
        )
    )
}

fn is_scalar_type(ty: Type, store: &TypeStorage) -> bool {
    is_primitive_scalar(ty, store) || is_scalar_wrapper(ty, store)
}

fn eval_unary(op: &UnaryOp, lit: &Literal) -> Option<Literal> {
    match (op, lit) {
        (UnaryOp::Neg, Literal::Int(i)) => i.checked_neg().map(Literal::Int),
        (UnaryOp::Neg, Literal::Float(f)) => Some(Literal::Float((-f.into_inner()).into())),
        (UnaryOp::Not, Literal::Bool(b)) => Some(Literal::Bool(!b)),
        (UnaryOp::Pos, Literal::Int(i)) => Some(Literal::Int(*i)),
        (UnaryOp::Pos, Literal::Float(f)) => Some(Literal::Float(*f)),
        _ => None,
    }
}

fn eval_builtin(name: &str, args: &[Option<&Literal>]) -> Option<Literal> {
    match (name, args) {
        ("Builtin_int64_add", [Some(Literal::Int(a)), Some(Literal::Int(b))]) => {
            Some(Literal::Int(a.wrapping_add(*b)))
        }
        ("Builtin_int64_sub", [Some(Literal::Int(a)), Some(Literal::Int(b))]) => {
            Some(Literal::Int(a.wrapping_sub(*b)))
        }
        ("Builtin_int64_mul", [Some(Literal::Int(a)), Some(Literal::Int(b))]) => {
            Some(Literal::Int(a.wrapping_mul(*b)))
        }
        ("Builtin_int64_div", [Some(Literal::Int(a)), Some(Literal::Int(b))])
            if *b != 0 && !(*a == i64::MIN && *b == -1) =>
        {
            Some(Literal::Int(a / b))
        }
        ("Builtin_int64_rem", [Some(Literal::Int(a)), Some(Literal::Int(b))])
            if *b != 0 && !(*a == i64::MIN && *b == -1) =>
        {
            Some(Literal::Int(a % b))
        }
        ("Builtin_int64_and", [Some(Literal::Int(a)), Some(Literal::Int(b))]) => {
            Some(Literal::Int(a & b))
        }
        ("Builtin_int64_or", [Some(Literal::Int(a)), Some(Literal::Int(b))]) => {
            Some(Literal::Int(a | b))
        }
        ("Builtin_int64_xor", [Some(Literal::Int(a)), Some(Literal::Int(b))]) => {
            Some(Literal::Int(a ^ b))
        }
        ("Builtin_int64_shl", [Some(Literal::Int(a)), Some(Literal::Int(b))])
            if (0..64).contains(b) =>
        {
            Some(Literal::Int(a.wrapping_shl(*b as u32)))
        }
        ("Builtin_int64_shr", [Some(Literal::Int(a)), Some(Literal::Int(b))])
            if (0..64).contains(b) =>
        {
            Some(Literal::Int(a.wrapping_shr(*b as u32)))
        }
        ("Builtin_int64_not", [Some(Literal::Int(a))]) => Some(Literal::Int(!a)),
        ("Builtin_int64_eq", [Some(Literal::Int(a)), Some(Literal::Int(b))]) => {
            Some(Literal::Bool(a == b))
        }
        (
            "Builtin_int64_ne" | "Builtin_int64_neq",
            [Some(Literal::Int(a)), Some(Literal::Int(b))],
        ) => Some(Literal::Bool(a != b)),
        ("Builtin_int64_lt", [Some(Literal::Int(a)), Some(Literal::Int(b))]) => {
            Some(Literal::Bool(a < b))
        }
        ("Builtin_int64_gt", [Some(Literal::Int(a)), Some(Literal::Int(b))]) => {
            Some(Literal::Bool(a > b))
        }
        ("Builtin_int64_le", [Some(Literal::Int(a)), Some(Literal::Int(b))]) => {
            Some(Literal::Bool(a <= b))
        }
        ("Builtin_int64_ge", [Some(Literal::Int(a)), Some(Literal::Int(b))]) => {
            Some(Literal::Bool(a >= b))
        }
        ("Builtin_bool_eq", [Some(Literal::Bool(a)), Some(Literal::Bool(b))]) => {
            Some(Literal::Bool(a == b))
        }
        (
            "Builtin_bool_ne" | "Builtin_bool_neq",
            [Some(Literal::Bool(a)), Some(Literal::Bool(b))],
        ) => Some(Literal::Bool(a != b)),
        _ => None,
    }
}

fn fold_and_propagate(func: &mut Function, store: &TypeStorage) -> bool {
    let mut changed = false;

    // Count writes to each local across the entire function to identify single-def SSA locals.
    let mut writes = vec![0u32; func.locals.len()];
    for &p in &func.params {
        writes[p.index()] += 1;
    }
    for block in &func.blocks {
        for inst in &block.insts {
            if let Some(dst) = inst.dst() {
                writes[dst.index()] += 1;
            }
            match inst {
                Inst::WritePlace { dst, .. } => {
                    if let PlaceRoot::Local(id) = dst.root {
                        writes[id.index()] += 2;
                    }
                }
                Inst::Call { args, .. } | Inst::CallIndirect { args, .. } => {
                    for arg in args {
                        if let CallArg::Mut(place) = arg
                            && let PlaceRoot::Local(id) = place.root
                        {
                            writes[id.index()] += 2;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    // Collect single-def constants, scalar copies, and single-def enum tags.
    let mut consts: HashMap<LocalId, (Literal, Type)> = HashMap::new();
    let mut aliases: HashMap<LocalId, LocalId> = HashMap::new();
    let mut enum_cases: HashMap<LocalId, symbols::interner::Symbol> = HashMap::new();

    for block in &mut func.blocks {
        for inst in &mut block.insts {
            // Fold BufferOp::NeedsDrop unconditionally!
            if let Inst::BufferOp {
                dst: Some(dst),
                op: BufferOp::NeedsDrop,
                elem_ty,
                ..
            } = inst
            {
                let dst = *dst;
                let needs = store.requires_drop(*elem_ty);
                let ty = func.locals[dst.index()].ty;
                *inst = Inst::Assign {
                    dst,
                    src: Operand::Const(Literal::Bool(needs), ty),
                    snapshot: false,
                };
                changed = true;
            }

            if let Some(dst) = inst.dst()
                && writes[dst.index()] == 1
            {
                let dst_ty = func.locals[dst.index()].ty;
                match inst {
                    Inst::Assign {
                        src: Operand::Const(lit, _),
                        ..
                    } => {
                        consts.insert(dst, (lit.clone(), dst_ty));
                    }
                    Inst::Assign {
                        src: Operand::Local(src),
                        snapshot: false,
                        ..
                    } if is_scalar_type(dst_ty, store) && writes[src.index()] == 1 => {
                        aliases.insert(dst, *src);
                    }
                    Inst::Record { fields, ty, .. }
                        if fields.len() == 1 && is_scalar_wrapper(*ty, store) =>
                    {
                        match &fields[0].1 {
                            Operand::Const(lit, _) => {
                                consts.insert(dst, (lit.clone(), dst_ty));
                            }
                            Operand::Local(src) if writes[src.index()] == 1 => {
                                aliases.insert(dst, *src);
                            }
                            _ => {}
                        }
                    }
                    Inst::ReadPlace { src, .. }
                        if src.fields.len() == 1
                            && is_scalar_wrapper(src.root_ty(&func.locals), store) =>
                    {
                        if let PlaceRoot::Local(base) = src.root
                            && writes[base.index()] == 1
                        {
                            aliases.insert(dst, base);
                        }
                    }
                    Inst::EnumCase { case, .. } => {
                        enum_cases.insert(dst, *case);
                    }
                    _ => {}
                }
            }
        }
    }

    // Resolve alias chains transitively.
    let resolve_local = |mut id: LocalId| -> Result<LocalId, (Literal, Type)> {
        for _ in 0..16 {
            if let Some(c) = consts.get(&id) {
                return Err(c.clone());
            }
            if let Some(&next) = aliases.get(&id) {
                if next == id {
                    break;
                }
                id = next;
            } else {
                break;
            }
        }
        if let Some(c) = consts.get(&id) {
            Err(c.clone())
        } else {
            Ok(id)
        }
    };

    let rewrite_op = |op: &mut Operand, locals: &[LocalDecl]| -> bool {
        if let Operand::Local(id) = *op {
            match resolve_local(id) {
                Err((lit, _)) => {
                    let ty = locals[id.index()].ty;
                    *op = Operand::Const(lit, ty);
                    return true;
                }
                Ok(target) if target != id => {
                    *op = Operand::Local(target);
                    return true;
                }
                _ => {}
            }
        }
        false
    };

    let locals = &func.locals;
    for block in &mut func.blocks {
        for inst in &mut block.insts {
            match inst {
                Inst::Assign { src, .. }
                | Inst::CopyValue { src, .. }
                | Inst::UnaryOp { operand: src, .. }
                | Inst::DropClosure { value: src, .. }
                | Inst::EnumPayload { subject: src, .. } => {
                    changed |= rewrite_op(src, locals);
                }
                Inst::WritePlace { src, .. } => {
                    changed |= rewrite_op(src, locals);
                }
                Inst::ReadPlace { dst, src, .. }
                    if src.fields.len() == 1 && is_scalar_wrapper(src.root_ty(locals), store) =>
                {
                    if let PlaceRoot::Local(base) = src.root {
                        match resolve_local(base) {
                            Err((lit, _)) => {
                                let dst = *dst;
                                let ty = locals[dst.index()].ty;
                                *inst = Inst::Assign {
                                    dst,
                                    src: Operand::Const(lit, ty),
                                    snapshot: false,
                                };
                                changed = true;
                                continue;
                            }
                            Ok(target) => {
                                let dst = *dst;
                                *inst = Inst::Assign {
                                    dst,
                                    src: Operand::Local(target),
                                    snapshot: false,
                                };
                                changed = true;
                                continue;
                            }
                        }
                    }
                }
                Inst::ReadPlace { .. } => {}
                Inst::Record { fields, .. } => {
                    for (_, op) in fields {
                        changed |= rewrite_op(op, locals);
                    }
                }
                Inst::EnumCase { payload, .. } => {
                    if let Some(op) = payload {
                        changed |= rewrite_op(op, locals);
                    }
                }
                Inst::ArrayLit { items, .. }
                | Inst::Builtin { args: items, .. }
                | Inst::BufferOp { args: items, .. } => {
                    for op in items {
                        changed |= rewrite_op(op, locals);
                    }
                }
                Inst::MakeClosure { captures, .. } => {
                    for op in captures {
                        changed |= rewrite_op(op, locals);
                    }
                }
                Inst::Call { args, .. } => {
                    for arg in args {
                        if let CallArg::Val { op, .. } = arg {
                            changed |= rewrite_op(op, locals);
                        }
                    }
                }
                Inst::CallIndirect { callee, args, .. } => {
                    changed |= rewrite_op(callee, locals);
                    for arg in args {
                        if let CallArg::Val { op, .. } = arg {
                            changed |= rewrite_op(op, locals);
                        }
                    }
                }
                Inst::MakeFnVal { .. } | Inst::StringLit { .. } => {}
            }

            // Constant-fold unary and numeric builtin ops.
            match inst {
                Inst::UnaryOp {
                    dst,
                    op,
                    operand: Operand::Const(lit, _),
                    ty,
                } => {
                    if let Some(folded) = eval_unary(op, lit) {
                        *inst = Inst::Assign {
                            dst: *dst,
                            src: Operand::Const(folded, *ty),
                            snapshot: false,
                        };
                        changed = true;
                    }
                }
                Inst::Builtin {
                    dst: Some(dst),
                    name,
                    args,
                    ret_ty,
                    ..
                } => {
                    let lits: Vec<Option<&Literal>> = args
                        .iter()
                        .map(|op| match op {
                            Operand::Const(lit, _) => Some(lit),
                            _ => None,
                        })
                        .collect();
                    if let Some(folded) = eval_builtin(name.as_str(), &lits) {
                        *inst = Inst::Assign {
                            dst: *dst,
                            src: Operand::Const(folded, *ret_ty),
                            snapshot: false,
                        };
                        changed = true;
                    }
                }
                Inst::Record { dst, ty, fields }
                    if fields.len() == 1 && is_scalar_wrapper(*ty, store) =>
                {
                    let src = fields[0].1.clone();
                    *inst = Inst::Assign {
                        dst: *dst,
                        src,
                        snapshot: false,
                    };
                    changed = true;
                }
                _ => {}
            }
        }

        // Rewrite and fold terminators.
        match &mut block.term {
            Terminator::Branch {
                cond,
                then_bb,
                else_bb,
            } => {
                changed |= rewrite_op(cond, locals);
                if *then_bb == *else_bb {
                    block.term = Terminator::Jump(*then_bb);
                    changed = true;
                } else if let Operand::Const(Literal::Bool(b), _) = cond {
                    let target = if *b { *then_bb } else { *else_bb };
                    block.term = Terminator::Jump(target);
                    changed = true;
                }
            }
            Terminator::Switch { subject, arms, .. } => {
                changed |= rewrite_op(subject, locals);
                if let Operand::Local(id) = subject
                    && let Some(case) = enum_cases.get(id)
                    && let Some(&(_, target)) = arms.iter().find(|(c, _)| c == case)
                {
                    block.term = Terminator::Jump(target);
                    changed = true;
                }
            }
            Terminator::Return(Some(op)) => {
                changed |= rewrite_op(op, locals);
            }
            Terminator::Jump(_) | Terminator::Return(None) | Terminator::Unreachable => {}
        }
    }

    changed
}

fn simplify_cfg(func: &mut Function) -> bool {
    let mut changed = false;

    // 1. Thread jumps through empty jump-only forwarding blocks.
    let mut forward = vec![None; func.blocks.len()];
    for (i, bb) in func.blocks.iter().enumerate() {
        if i > 0
            && bb.insts.is_empty()
            && let Terminator::Jump(target) = bb.term
            && target.index() != i
        {
            forward[i] = Some(target);
        }
    }
    let resolve_bb = |mut bb: BlockId| {
        for _ in 0..16 {
            if let Some(next) = forward[bb.index()] {
                bb = next;
            } else {
                break;
            }
        }
        bb
    };
    for bb in &mut func.blocks {
        match &mut bb.term {
            Terminator::Jump(t) => {
                let r = resolve_bb(*t);
                if r != *t {
                    *t = r;
                    changed = true;
                }
            }
            Terminator::Branch {
                then_bb, else_bb, ..
            } => {
                let rt = resolve_bb(*then_bb);
                let re = resolve_bb(*else_bb);
                if rt != *then_bb || re != *else_bb {
                    *then_bb = rt;
                    *else_bb = re;
                    changed = true;
                }
                if *then_bb == *else_bb {
                    bb.term = Terminator::Jump(*then_bb);
                    changed = true;
                }
            }
            Terminator::Switch { arms, .. } => {
                for (_, target) in arms {
                    let r = resolve_bb(*target);
                    if r != *target {
                        *target = r;
                        changed = true;
                    }
                }
            }
            Terminator::Return(_) | Terminator::Unreachable => {}
        }
    }

    // 2. Compute reachability from bb0.
    let mut reachable = vec![false; func.blocks.len()];
    let mut queue = VecDeque::new();
    reachable[0] = true;
    queue.push_back(BlockId(0));
    while let Some(bb) = queue.pop_front() {
        for succ in func.blocks[bb.index()].term.successors() {
            if !reachable[succ.index()] {
                reachable[succ.index()] = true;
                queue.push_back(succ);
            }
        }
    }

    // 3. Merge single-predecessor jump targets (A -> B where pred(B) == {A} and B != 0).
    let mut pred_count = vec![0u32; func.blocks.len()];
    for (i, bb) in func.blocks.iter().enumerate() {
        if !reachable[i] {
            continue;
        }
        for succ in bb.term.successors() {
            pred_count[succ.index()] += 1;
        }
    }
    for i in 0..func.blocks.len() {
        if !reachable[i] {
            continue;
        }
        while let Terminator::Jump(next) = func.blocks[i].term {
            let n = next.index();
            if n == 0 || n == i || !reachable[n] || pred_count[n] != 1 {
                break;
            }
            let mut next_insts = std::mem::take(&mut func.blocks[n].insts);
            let next_term = std::mem::replace(&mut func.blocks[n].term, Terminator::Unreachable);
            func.blocks[i].insts.append(&mut next_insts);
            func.blocks[i].term = next_term;
            reachable[n] = false;
            changed = true;
        }
    }

    // 4. Compact unreachable blocks out of `func.blocks`.
    if reachable.iter().any(|&r| !r) {
        let mut remap = vec![BlockId(0); func.blocks.len()];
        let mut new_blocks = Vec::with_capacity(func.blocks.len());
        for (old_idx, bb) in func.blocks.drain(..).enumerate() {
            if reachable[old_idx] {
                remap[old_idx] = BlockId(new_blocks.len() as u32);
                new_blocks.push(bb);
            }
        }
        for bb in &mut new_blocks {
            match &mut bb.term {
                Terminator::Jump(t) => *t = remap[t.index()],
                Terminator::Branch {
                    then_bb, else_bb, ..
                } => {
                    *then_bb = remap[then_bb.index()];
                    *else_bb = remap[else_bb.index()];
                }
                Terminator::Switch { arms, .. } => {
                    for (_, t) in arms {
                        *t = remap[t.index()];
                    }
                }
                Terminator::Return(_) | Terminator::Unreachable => {}
            }
        }
        func.blocks = new_blocks;
        changed = true;
    }

    changed
}

fn eliminate_dead_insts(func: &mut Function) -> bool {
    let mut used = HashSet::new();
    let mark_op = |op: &Operand, used: &mut HashSet<LocalId>| {
        if let Operand::Local(id) = op {
            used.insert(*id);
        }
    };
    let mark_place = |place: &Place, used: &mut HashSet<LocalId>| {
        if let PlaceRoot::Local(id) = place.root {
            used.insert(id);
        }
    };

    for bb in &func.blocks {
        for inst in &bb.insts {
            match inst {
                Inst::Assign { src, .. }
                | Inst::CopyValue { src, .. }
                | Inst::UnaryOp { operand: src, .. }
                | Inst::DropClosure { value: src, .. }
                | Inst::EnumPayload { subject: src, .. } => mark_op(src, &mut used),
                Inst::ReadPlace { src, .. } => mark_place(src, &mut used),
                Inst::WritePlace { dst, src } => {
                    mark_place(dst, &mut used);
                    mark_op(src, &mut used);
                }
                Inst::Record { fields, .. } => {
                    for (_, op) in fields {
                        mark_op(op, &mut used);
                    }
                }
                Inst::EnumCase { payload, .. } => {
                    if let Some(op) = payload {
                        mark_op(op, &mut used);
                    }
                }
                Inst::ArrayLit { items, .. }
                | Inst::Builtin { args: items, .. }
                | Inst::BufferOp { args: items, .. } => {
                    for op in items {
                        mark_op(op, &mut used);
                    }
                }
                Inst::MakeClosure {
                    captures,
                    stack_env,
                    ..
                } => {
                    for op in captures {
                        mark_op(op, &mut used);
                    }
                    if let Some(env) = stack_env {
                        used.insert(*env);
                    }
                }
                Inst::Call { args, .. } => {
                    for arg in args {
                        match arg {
                            CallArg::Val { op, .. } => mark_op(op, &mut used),
                            CallArg::Mut(place) => mark_place(place, &mut used),
                        }
                    }
                }
                Inst::CallIndirect { callee, args, .. } => {
                    mark_op(callee, &mut used);
                    for arg in args {
                        match arg {
                            CallArg::Val { op, .. } => mark_op(op, &mut used),
                            CallArg::Mut(place) => mark_place(place, &mut used),
                        }
                    }
                }
                Inst::MakeFnVal { .. } | Inst::StringLit { .. } => {}
            }
        }
        match &bb.term {
            Terminator::Branch { cond, .. } => mark_op(cond, &mut used),
            Terminator::Switch { subject, .. } => mark_op(subject, &mut used),
            Terminator::Return(Some(op)) => mark_op(op, &mut used),
            _ => {}
        }
    }

    let mut changed = false;
    for bb in &mut func.blocks {
        let before = bb.insts.len();
        bb.insts.retain(|inst| {
            if inst.has_side_effects() {
                return true;
            }
            inst.dst().is_some_and(|dst| used.contains(&dst))
        });
        if bb.insts.len() != before {
            changed = true;
        }
    }
    changed
}
