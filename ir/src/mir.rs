//! Typed control-flow graph mid-end IR (MIR) sitting between `semantic` and `codegen`.
use std::fmt;

use errors::{FileId, SimpleSpan};
use symbols::interner::Symbol;
use syntax::{
    ast::{Literal, ParamMode, Prototype, UnaryOp},
    ty::{BufferOp, Type},
    type_provider::TypeStorage,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LocalId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockId(pub u32);

impl LocalId {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

impl BlockId {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

impl fmt::Display for LocalId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "_{}", self.0)
    }
}

impl fmt::Display for BlockId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "bb{}", self.0)
    }
}

pub struct Program {
    pub globals: Vec<(Symbol, Type)>,
    pub prototypes: Vec<Prototype>,
    pub functions: Vec<Function>,
    pub file_id: FileId,
    pub store: TypeStorage,
}

#[derive(Clone, Debug)]
pub struct LocalDecl {
    pub name: Symbol,
    pub ty: Type,
    pub mutable: bool,
    pub param_mode: Option<ParamMode>,
}

#[derive(Clone, Debug)]
pub struct Function {
    pub prototype: Prototype,
    /// `LocalId` for each parameter in `prototype.params` order (same length as `prototype.params`).
    pub params: Vec<LocalId>,
    pub locals: Vec<LocalDecl>,
    pub blocks: Vec<Block>,
    /// True if this function originated in the bundled standard library.
    pub is_stdlib: bool,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub insts: Vec<Inst>,
    pub term: Terminator,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Operand {
    Local(LocalId),
    Global(Symbol, Type),
    Const(Literal, Type),
}

impl Operand {
    pub fn ty(&self, locals: &[LocalDecl]) -> Type {
        match self {
            Operand::Local(id) => locals[id.index()].ty,
            Operand::Global(_, ty) | Operand::Const(_, ty) => *ty,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PlaceRoot {
    Local(LocalId),
    Global(Symbol, Type),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Place {
    pub root: PlaceRoot,
    pub fields: Vec<(Symbol, Type)>,
    pub ty: Type,
    pub span: SimpleSpan,
}

impl Place {
    pub fn local(id: LocalId, ty: Type, span: SimpleSpan) -> Self {
        Self {
            root: PlaceRoot::Local(id),
            fields: Vec::new(),
            ty,
            span,
        }
    }

    pub fn global(name: Symbol, ty: Type, span: SimpleSpan) -> Self {
        Self {
            root: PlaceRoot::Global(name, ty),
            fields: Vec::new(),
            ty,
            span,
        }
    }

    pub fn root_ty(&self, locals: &[LocalDecl]) -> Type {
        match self.root {
            PlaceRoot::Local(id) => locals[id.index()].ty,
            PlaceRoot::Global(_, ty) => ty,
        }
    }
}

#[derive(Clone, Debug)]
pub enum CallArg {
    Val { op: Operand, snapshot: bool },
    Mut(Place),
}

#[derive(Clone, Debug)]
pub enum Inst {
    /// Assign an operand to a local. If `snapshot` is true and the value is indirect,
    /// copy into independent stack storage owned by `dst`.
    Assign {
        dst: LocalId,
        src: Operand,
        snapshot: bool,
    },
    /// Read a place into `dst`. If `snapshot` is true and the value is indirect,
    /// copy into independent stack storage owned by `dst`.
    ReadPlace {
        dst: LocalId,
        src: Place,
        snapshot: bool,
    },
    /// Write `src` into a mutable local, field, or global place.
    WritePlace {
        dst: Place,
        src: Operand,
    },
    /// Deep value copy with recursive retain of buffer/callable fields (`ExprKind::Copy`).
    CopyValue {
        dst: LocalId,
        src: Operand,
        ty: Type,
    },
    UnaryOp {
        dst: LocalId,
        op: UnaryOp,
        operand: Operand,
        ty: Type,
    },
    Record {
        dst: LocalId,
        ty: Type,
        fields: Vec<(Symbol, Operand)>,
    },
    EnumCase {
        dst: LocalId,
        ty: Type,
        case: Symbol,
        payload: Option<Operand>,
    },
    /// Project payload of an enum subject inside a matched arm.
    EnumPayload {
        dst: LocalId,
        subject: Operand,
        subject_ty: Type,
        case: Symbol,
        ty: Type,
        span: SimpleSpan,
    },
    ArrayLit {
        dst: LocalId,
        elem_ty: Type,
        ty: Type,
        items: Vec<Operand>,
        span: SimpleSpan,
    },
    StringLit {
        dst: LocalId,
        ty: Type,
        bytes: Vec<u8>,
        span: SimpleSpan,
    },
    MakeFnVal {
        dst: LocalId,
        ty: Type,
        func: Symbol,
        span: SimpleSpan,
    },
    MakeClosure {
        dst: LocalId,
        ty: Type,
        func: Symbol,
        captures: Vec<Operand>,
        env_ty: Type,
        destructor: Symbol,
        /// When `Some(env_local)`, escape analysis proved the closure never escapes,
        /// so the environment lives in `env_local`'s stack slot instead of the heap.
        stack_env: Option<LocalId>,
        span: SimpleSpan,
    },
    DropClosure {
        value: Operand,
        span: SimpleSpan,
    },
    Call {
        dst: Option<LocalId>,
        callee: Symbol,
        args: Vec<CallArg>,
        ret_ty: Type,
        span: SimpleSpan,
    },
    CallIndirect {
        dst: Option<LocalId>,
        callee: Operand,
        args: Vec<CallArg>,
        ret_ty: Type,
        span: SimpleSpan,
    },
    Builtin {
        dst: Option<LocalId>,
        name: Symbol,
        args: Vec<Operand>,
        ret_ty: Type,
        span: SimpleSpan,
    },
    BufferOp {
        dst: Option<LocalId>,
        op: BufferOp,
        elem_ty: Type,
        args: Vec<Operand>,
        /// When `false`, BCE proved the index/range is in bounds and codegen may omit traps.
        checked: bool,
        span: SimpleSpan,
    },
}

#[derive(Clone, Debug)]
pub enum Terminator {
    Jump(BlockId),
    Branch {
        cond: Operand,
        then_bb: BlockId,
        else_bb: BlockId,
    },
    Switch {
        subject: Operand,
        subject_ty: Type,
        arms: Vec<(Symbol, BlockId)>,
        span: SimpleSpan,
    },
    Return(Option<Operand>),
    Unreachable,
}

impl Inst {
    pub fn dst(&self) -> Option<LocalId> {
        match self {
            Inst::Assign { dst, .. }
            | Inst::ReadPlace { dst, .. }
            | Inst::CopyValue { dst, .. }
            | Inst::UnaryOp { dst, .. }
            | Inst::Record { dst, .. }
            | Inst::EnumCase { dst, .. }
            | Inst::EnumPayload { dst, .. }
            | Inst::ArrayLit { dst, .. }
            | Inst::StringLit { dst, .. }
            | Inst::MakeFnVal { dst, .. }
            | Inst::MakeClosure { dst, .. } => Some(*dst),
            Inst::Call { dst, .. }
            | Inst::CallIndirect { dst, .. }
            | Inst::Builtin { dst, .. }
            | Inst::BufferOp { dst, .. } => *dst,
            Inst::WritePlace { .. } | Inst::DropClosure { .. } => None,
        }
    }

    pub fn has_side_effects(&self) -> bool {
        match self {
            Inst::Assign { .. }
            | Inst::ReadPlace { .. }
            | Inst::UnaryOp { .. }
            | Inst::Record { .. }
            | Inst::EnumCase { .. }
            | Inst::EnumPayload { .. }
            | Inst::StringLit { .. }
            | Inst::MakeFnVal { .. } => false,
            Inst::ArrayLit { items, .. } => !items.is_empty(),
            Inst::BufferOp { op, checked, .. } => match op {
                BufferOp::NeedsDrop | BufferOp::SizeOf | BufferOp::IsUnique => false,
                BufferOp::Load => *checked,
                _ => true,
            },
            Inst::Builtin { name, .. } => {
                let s = name.as_str();
                matches!(
                    s,
                    "Builtin_int64_div"
                        | "Builtin_int64_rem"
                        | "Builtin_int64_shl"
                        | "Builtin_int64_shr"
                        | "Builtin_write_byte"
                        | "Builtin_test_fail"
                ) || s.starts_with("Builtin_io_")
            }
            Inst::WritePlace { .. }
            | Inst::CopyValue { .. }
            | Inst::MakeClosure { .. }
            | Inst::DropClosure { .. }
            | Inst::Call { .. }
            | Inst::CallIndirect { .. } => true,
        }
    }
}

impl Terminator {
    pub fn successors(&self) -> Vec<BlockId> {
        match self {
            Terminator::Jump(bb) => vec![*bb],
            Terminator::Branch {
                then_bb, else_bb, ..
            } => vec![*then_bb, *else_bb],
            Terminator::Switch { arms, .. } => arms.iter().map(|(_, bb)| *bb).collect(),
            Terminator::Return(_) | Terminator::Unreachable => vec![],
        }
    }
}

impl fmt::Display for Operand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Operand::Local(id) => write!(f, "{id}"),
            Operand::Global(name, _) => write!(f, "@{name}"),
            Operand::Const(lit, _) => write!(f, "{lit}"),
        }
    }
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.root {
            PlaceRoot::Local(id) => write!(f, "{id}")?,
            PlaceRoot::Global(name, _) => write!(f, "@{name}")?,
        }
        for (field, _) in &self.fields {
            write!(f, ".{field}")?;
        }
        Ok(())
    }
}

impl fmt::Display for CallArg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CallArg::Val { op, snapshot: true } => write!(f, "snap({op})"),
            CallArg::Val {
                op,
                snapshot: false,
            } => write!(f, "{op}"),
            CallArg::Mut(place) => write!(f, "&mut {place}"),
        }
    }
}

impl fmt::Display for Function {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "fn {}(", self.prototype.name)?;
        for (i, id) in self.params.iter().enumerate() {
            if i > 0 {
                write!(f, ", ")?;
            }
            let decl = &self.locals[id.index()];
            write!(f, "{id}:{}", decl.name)?;
        }
        writeln!(f, ") {{")?;
        for (i, bb) in self.blocks.iter().enumerate() {
            writeln!(f, "  bb{i}:")?;
            for inst in &bb.insts {
                writeln!(f, "    {inst:?}")?;
            }
            writeln!(f, "    {:?}", bb.term)?;
        }
        writeln!(f, "}}")
    }
}
