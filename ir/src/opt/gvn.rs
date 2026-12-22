//! Dominator-tree & intra-block Global Value Numbering (GVN / CSE) for pure operations and unmutated reads.
use std::collections::HashMap;

use symbols::interner::Symbol;
use syntax::{
    ast::{Literal, UnaryOp},
    ty::{BufferOp, TypeId},
    type_provider::TypeStorage,
};

use crate::{cfg, mir::*};

pub fn run(program: &mut Program) -> bool {
    let mut changed = false;
    for func in &mut program.functions {
        changed |= optimize_function(func, &program.store);
    }
    changed
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum OpKey {
    Local(LocalId),
    Global(&'static str),
    Int(i64),
    Float(u64),
    Bool(bool),
    Nil,
}

impl OpKey {
    fn from_operand(op: &Operand) -> Option<Self> {
        Some(match op {
            Operand::Local(id) => Self::Local(*id),
            Operand::Global(sym, _) => Self::Global(sym.as_str()),
            Operand::Const(Literal::Int(i), _) => Self::Int(*i),
            Operand::Const(Literal::Float(f), _) => Self::Float(f.into_inner().to_bits()),
            Operand::Const(Literal::Bool(b), _) => Self::Bool(*b),
            Operand::Const(Literal::Nil, _) => Self::Nil,
            Operand::Const(Literal::Str(_), _) => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum RootKey {
    Local(LocalId),
    Global(Symbol),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum ExprKey {
    Intrinsic(Intrinsic, Vec<OpKey>),
    Unary(UnaryOp, OpKey, TypeId),
    BufferQuery(BufferOp, TypeId),
    ReadPlace(RootKey, Vec<Symbol>, TypeId),
}

impl ExprKey {
    fn from_inst(
        inst: &Inst,
        locals: &[LocalDecl],
        store: &TypeStorage,
    ) -> Option<(LocalId, Self)> {
        match inst {
            Inst::Intrinsic {
                dst: Some(dst),
                op,
                args,
                ..
            } if op.is_pure() => {
                let mut keys: Vec<OpKey> = args
                    .iter()
                    .map(OpKey::from_operand)
                    .collect::<Option<_>>()?;
                if op.is_commutative() && keys.len() == 2 && keys[1] < keys[0] {
                    keys.swap(0, 1);
                }
                Some((*dst, Self::Intrinsic(*op, keys)))
            }
            Inst::UnaryOp {
                dst,
                op,
                operand,
                ty,
            } => Some((
                *dst,
                Self::Unary(*op, OpKey::from_operand(operand)?, ty.get_id()),
            )),
            Inst::BufferOp {
                dst: Some(dst),
                op: op @ (BufferOp::SizeOf | BufferOp::NeedsDrop),
                elem_ty,
                ..
            } => Some((*dst, Self::BufferQuery(*op, elem_ty.get_id()))),
            Inst::ReadPlace {
                dst,
                src,
                snapshot: false,
            } if !store.requires_drop(locals[dst.index()].ty) => {
                let root = match src.root {
                    PlaceRoot::Local(id) => RootKey::Local(id),
                    PlaceRoot::Global(sym, _) => RootKey::Global(sym),
                };
                let fields = src.fields.iter().map(|(f, _)| *f).collect();
                Some((
                    *dst,
                    Self::ReadPlace(root, fields, locals[dst.index()].ty.get_id()),
                ))
            }
            _ => None,
        }
    }

    fn mentions_local(&self, target: LocalId) -> bool {
        match self {
            Self::Intrinsic(_, args) => args.contains(&OpKey::Local(target)),
            Self::Unary(_, a, _) => *a == OpKey::Local(target),
            Self::ReadPlace(RootKey::Local(r), _, _) => *r == target,
            Self::BufferQuery(..) | Self::ReadPlace(RootKey::Global(_), _, _) => false,
        }
    }

    fn reads_global(&self) -> bool {
        match self {
            Self::Intrinsic(_, args) => args.iter().any(|a| matches!(a, OpKey::Global(_))),
            Self::Unary(_, a, _) => matches!(a, OpKey::Global(_)),
            Self::ReadPlace(RootKey::Global(_), _, _) => true,
            _ => false,
        }
    }

    /// True if every referenced local has a single write in the function and no global is read.
    fn is_globally_immutable(&self, writes: &[u32]) -> bool {
        if self.reads_global() {
            return false;
        }
        match self {
            Self::Intrinsic(_, args) => args.iter().all(|a| match a {
                OpKey::Local(id) => writes[id.index()] == 1,
                _ => true,
            }),
            Self::Unary(_, a, _) => match a {
                OpKey::Local(id) => writes[id.index()] == 1,
                _ => true,
            },
            Self::ReadPlace(RootKey::Local(r), _, _) => writes[r.index()] == 1,
            Self::BufferQuery(..) => true,
            Self::ReadPlace(RootKey::Global(_), _, _) => false,
        }
    }
}

struct GvnCtx<'a> {
    func: &'a mut Function,
    store: &'a TypeStorage,
    preds: Vec<Vec<usize>>,
    dom_children: Vec<Vec<usize>>,
    writes: Vec<u32>,
    immutable_table: HashMap<ExprKey, LocalId>,
    changed: bool,
}

impl GvnCtx<'_> {
    fn visit_block(&mut self, bb: usize, mut block_table: HashMap<ExprKey, LocalId>) {
        let mut added_immutable: Vec<ExprKey> = Vec::new();
        let locals = self.func.locals.clone();

        for inst in &mut self.func.blocks[bb].insts {
            if let Some((dst, key)) = ExprKey::from_inst(inst, &locals, self.store) {
                if let Some(&prev) = self
                    .immutable_table
                    .get(&key)
                    .or_else(|| block_table.get(&key))
                    && prev != dst
                {
                    *inst = Inst::Assign {
                        dst,
                        src: Operand::Local(prev),
                        snapshot: false,
                    };
                    self.changed = true;
                    // `dst` is overwritten; invalidate entries referencing `dst`.
                    block_table.retain(|k, v| *v != dst && !k.mentions_local(dst));
                    continue;
                }

                // Invalidate entries affected by writing `dst`.
                block_table.retain(|k, v| *v != dst && !k.mentions_local(dst));

                if !key.mentions_local(dst) {
                    if self.writes[dst.index()] == 1 && key.is_globally_immutable(&self.writes) {
                        if !self.immutable_table.contains_key(&key) {
                            self.immutable_table.insert(key.clone(), dst);
                            added_immutable.push(key);
                        }
                    } else {
                        block_table.insert(key, dst);
                    }
                }
                continue;
            }

            // Non-GVN instruction: invalidate mutable entries affected by its writes/effects.
            if let Some(dst) = inst.dst() {
                block_table.retain(|k, v| *v != dst && !k.mentions_local(dst));
            }
            inst.for_each_place(|place, is_mut| {
                if is_mut {
                    match place.root {
                        PlaceRoot::Local(id) => {
                            block_table.retain(|k, v| *v != id && !k.mentions_local(id));
                        }
                        PlaceRoot::Global(..) => {
                            block_table.retain(|k, _| !k.reads_global());
                        }
                    }
                }
            });
            if matches!(inst, Inst::Call { .. } | Inst::CallIndirect { .. }) {
                block_table.retain(|k, _| !k.reads_global());
            }
        }

        let children = self.dom_children[bb].clone();
        for child in children {
            let child_table = if self.preds[child].len() == 1 {
                block_table.clone()
            } else {
                HashMap::new()
            };
            self.visit_block(child, child_table);
        }

        for key in added_immutable {
            self.immutable_table.remove(&key);
        }
    }
}

fn optimize_function(func: &mut Function, store: &TypeStorage) -> bool {
    let n = func.blocks.len();
    if n == 0 {
        return false;
    }
    let preds = cfg::predecessors(func);
    let doms = cfg::dominators(n, &preds);
    let idom = cfg::immediate_dominators(&doms);
    let writes = cfg::write_counts(func);

    let mut dom_children = vec![Vec::new(); n];
    for (b, parent) in idom.iter().enumerate() {
        if let Some(p) = *parent {
            dom_children[p].push(b);
        }
    }

    let mut ctx = GvnCtx {
        func,
        store,
        preds,
        dom_children,
        writes,
        immutable_table: HashMap::new(),
        changed: false,
    };
    ctx.visit_block(0, HashMap::new());
    ctx.changed
}
