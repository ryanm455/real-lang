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

/// Typed compiler intrinsics replacing stringly-typed `Builtin_*` dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Intrinsic {
    // 64-bit integer arithmetic & bitwise
    IntAdd,
    IntSub,
    IntMul,
    IntDiv,
    IntRem,
    IntAnd,
    IntOr,
    IntXor,
    IntShl,
    IntShr,
    IntNot,
    // 64-bit integer & bool comparisons
    IntEq,
    IntNe,
    IntLt,
    IntGt,
    IntLe,
    IntGe,
    BoolEq,
    BoolNe,
    // 64-bit float arithmetic, comparisons, and math
    FloatAdd,
    FloatSub,
    FloatMul,
    FloatDiv,
    FloatEq,
    FloatNe,
    FloatLt,
    FloatGt,
    FloatLe,
    FloatGe,
    FloatAbs,
    FloatSqrt,
    FloatFloor,
    FloatCeil,
    FloatNearest,
    FloatTrunc,
    // Conversions
    IntToByte,
    ByteToInt,
    IntToFloat,
    FloatToInt,
    // Stdio & runtime
    IoNull,
    IoIsNull,
    IoOpen,
    IoStdinByte,
    IoWriteBytes,
    IoWriteStdout,
    IoReadAt,
    IoClose,
    WriteByte,
    TestFail,
}

impl Intrinsic {
    pub fn from_name(name: &str) -> Option<Self> {
        let rest = name.strip_prefix("Builtin_")?;
        Some(match rest {
            "int64_add" => Self::IntAdd,
            "int64_sub" => Self::IntSub,
            "int64_mul" => Self::IntMul,
            "int64_div" => Self::IntDiv,
            "int64_rem" => Self::IntRem,
            "int64_and" => Self::IntAnd,
            "int64_or" => Self::IntOr,
            "int64_xor" => Self::IntXor,
            "int64_shl" => Self::IntShl,
            "int64_shr" => Self::IntShr,
            "int64_not" => Self::IntNot,
            "int64_eq" => Self::IntEq,
            "int64_ne" | "int64_neq" => Self::IntNe,
            "int64_lt" => Self::IntLt,
            "int64_gt" => Self::IntGt,
            "int64_le" => Self::IntLe,
            "int64_ge" => Self::IntGe,
            "bool_eq" => Self::BoolEq,
            "bool_ne" | "bool_neq" => Self::BoolNe,
            "float64_add" => Self::FloatAdd,
            "float64_sub" => Self::FloatSub,
            "float64_mul" => Self::FloatMul,
            "float64_div" => Self::FloatDiv,
            "float64_eq" => Self::FloatEq,
            "float64_ne" | "float64_neq" => Self::FloatNe,
            "float64_lt" => Self::FloatLt,
            "float64_gt" => Self::FloatGt,
            "float64_le" => Self::FloatLe,
            "float64_ge" => Self::FloatGe,
            "float64_abs" => Self::FloatAbs,
            "float64_sqrt" => Self::FloatSqrt,
            "float64_floor" => Self::FloatFloor,
            "float64_ceil" => Self::FloatCeil,
            "float64_nearest" => Self::FloatNearest,
            "float64_trunc" => Self::FloatTrunc,
            "int_to_byte" => Self::IntToByte,
            "byte_to_int" => Self::ByteToInt,
            "int64_to_float64" => Self::IntToFloat,
            "float64_to_int64" => Self::FloatToInt,
            "io_null" => Self::IoNull,
            "io_is_null" => Self::IoIsNull,
            "io_open" => Self::IoOpen,
            "io_stdin_byte" => Self::IoStdinByte,
            "io_write_bytes" => Self::IoWriteBytes,
            "io_write_stdout" => Self::IoWriteStdout,
            "io_read_at" => Self::IoReadAt,
            "io_close" => Self::IoClose,
            "write_byte" => Self::WriteByte,
            "test_fail" => Self::TestFail,
            _ => return None,
        })
    }

    pub fn has_side_effects(self) -> bool {
        matches!(
            self,
            Self::IntDiv
                | Self::IntRem
                | Self::IntShl
                | Self::IntShr
                | Self::FloatToInt
                | Self::IoOpen
                | Self::IoStdinByte
                | Self::IoWriteBytes
                | Self::IoWriteStdout
                | Self::IoReadAt
                | Self::IoClose
                | Self::WriteByte
                | Self::TestFail
        )
    }

    pub fn is_pure(self) -> bool {
        !self.has_side_effects()
    }

    pub fn is_commutative(self) -> bool {
        matches!(
            self,
            Self::IntAdd
                | Self::IntMul
                | Self::IntAnd
                | Self::IntOr
                | Self::IntXor
                | Self::IntEq
                | Self::IntNe
                | Self::FloatAdd
                | Self::FloatMul
                | Self::FloatEq
                | Self::FloatNe
                | Self::BoolEq
                | Self::BoolNe
        )
    }
}

pub struct Program {
    pub globals: Vec<(Symbol, Type)>,
    pub prototypes: Vec<Prototype>,
    pub functions: Vec<Function>,
    pub file_id: FileId,
    pub store: TypeStorage,
}

impl fmt::Display for Program {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (name, ty) in &self.globals {
            writeln!(f, "global @{name}: {ty};")?;
        }
        for func in &self.functions {
            writeln!(f, "{func}")?;
        }
        Ok(())
    }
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
    Assign {
        dst: LocalId,
        src: Operand,
        snapshot: bool,
    },
    ReadPlace {
        dst: LocalId,
        src: Place,
        snapshot: bool,
    },
    WritePlace {
        dst: Place,
        src: Operand,
    },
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
        /// When `Some(env_local)`, escape analysis promoted the environment to a stack slot.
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
    Intrinsic {
        dst: Option<LocalId>,
        op: Intrinsic,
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

macro_rules! for_each_operand_impl {
    ($self:expr, $f:expr) => {
        match $self {
            Inst::Assign { src, .. }
            | Inst::CopyValue { src, .. }
            | Inst::UnaryOp { operand: src, .. }
            | Inst::DropClosure { value: src, .. }
            | Inst::EnumPayload { subject: src, .. }
            | Inst::WritePlace { src, .. } => $f(src),
            Inst::Record { fields, .. } => {
                for (_, op) in fields {
                    $f(op);
                }
            }
            Inst::EnumCase { payload, .. } => {
                if let Some(op) = payload {
                    $f(op);
                }
            }
            Inst::ArrayLit { items, .. }
            | Inst::Intrinsic { args: items, .. }
            | Inst::BufferOp { args: items, .. }
            | Inst::MakeClosure {
                captures: items, ..
            } => {
                for op in items {
                    $f(op);
                }
            }
            Inst::Call { args, .. } => {
                for arg in args {
                    if let CallArg::Val { op, .. } = arg {
                        $f(op);
                    }
                }
            }
            Inst::CallIndirect { callee, args, .. } => {
                $f(callee);
                for arg in args {
                    if let CallArg::Val { op, .. } = arg {
                        $f(op);
                    }
                }
            }
            Inst::ReadPlace { .. } | Inst::MakeFnVal { .. } | Inst::StringLit { .. } => {}
        }
    };
}

macro_rules! for_each_place_impl {
    ($self:expr, $f:expr) => {
        match $self {
            Inst::ReadPlace { src, .. } => $f(src, false),
            Inst::WritePlace { dst, .. } => $f(dst, true),
            Inst::Call { args, .. } | Inst::CallIndirect { args, .. } => {
                for arg in args {
                    if let CallArg::Mut(place) = arg {
                        $f(place, true);
                    }
                }
            }
            _ => {}
        }
    };
}

macro_rules! for_each_term_operand_impl {
    ($self:expr, $f:expr) => {
        match $self {
            Terminator::Branch { cond, .. } => $f(cond),
            Terminator::Switch { subject, .. } => $f(subject),
            Terminator::Return(Some(op)) => $f(op),
            _ => {}
        }
    };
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
            | Inst::Intrinsic { dst, .. }
            | Inst::BufferOp { dst, .. } => *dst,
            Inst::WritePlace { .. } | Inst::DropClosure { .. } => None,
        }
    }

    pub fn dst_mut(&mut self) -> Option<&mut LocalId> {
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
            | Inst::MakeClosure { dst, .. } => Some(dst),
            Inst::Call { dst, .. }
            | Inst::CallIndirect { dst, .. }
            | Inst::Intrinsic { dst, .. }
            | Inst::BufferOp { dst, .. } => dst.as_mut(),
            Inst::WritePlace { .. } | Inst::DropClosure { .. } => None,
        }
    }

    pub fn is_call(&self) -> bool {
        matches!(self, Inst::Call { .. } | Inst::CallIndirect { .. })
    }

    /// Visit every function symbol referenced by this instruction with `is_address_taken`.
    pub fn for_each_fn_ref(&self, mut f: impl FnMut(Symbol, bool)) {
        match self {
            Inst::Call { callee, .. } => f(*callee, false),
            Inst::MakeFnVal { func, .. } => f(*func, true),
            Inst::MakeClosure {
                func, destructor, ..
            } => {
                f(*func, true);
                f(*destructor, true);
            }
            _ => {}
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
            Inst::Intrinsic { op, .. } => op.has_side_effects(),
            Inst::WritePlace { .. }
            | Inst::CopyValue { .. }
            | Inst::MakeClosure { .. }
            | Inst::DropClosure { .. }
            | Inst::Call { .. }
            | Inst::CallIndirect { .. } => true,
        }
    }

    /// Visit every `Operand` read by this instruction.
    pub fn for_each_operand(&self, mut f: impl FnMut(&Operand)) {
        for_each_operand_impl!(self, f);
    }

    /// Mutably visit every `Operand` read by this instruction.
    pub fn for_each_operand_mut(&mut self, mut f: impl FnMut(&mut Operand)) {
        for_each_operand_impl!(self, f);
    }

    /// Visit every `Place` referenced by this instruction (`is_mut = true` for writes/`Mut` args).
    pub fn for_each_place(&self, mut f: impl FnMut(&Place, bool)) {
        for_each_place_impl!(self, f);
    }

    /// Mutably visit every `Place` referenced by this instruction (`is_mut = true` for writes/`Mut` args).
    pub fn for_each_place_mut(&mut self, mut f: impl FnMut(&mut Place, bool)) {
        for_each_place_impl!(self, f);
    }

    /// Visit every root mutated by this instruction (`dst` and any mutated `Place` root).
    pub fn for_each_mutated_root(&self, mut f: impl FnMut(&PlaceRoot)) {
        if let Some(dst) = self.dst() {
            f(&PlaceRoot::Local(dst));
        }
        self.for_each_place(|place, is_mut| {
            if is_mut {
                f(&place.root);
            }
        });
    }

    /// True if this instruction completely overwrites `target` (ignoring partial field writes).
    pub fn is_full_local_write(&self, target: LocalId) -> bool {
        self.dst() == Some(target)
            || matches!(
                self,
                Inst::WritePlace { dst, .. }
                    if dst.fields.is_empty() && matches!(dst.root, PlaceRoot::Local(id) if id == target)
            )
    }

    /// Visit every `LocalId` read or mutated (excluding `self.dst()`).
    pub fn for_each_local_use(&self, mut f: impl FnMut(LocalId)) {
        self.for_each_operand(|op| {
            if let Operand::Local(id) = op {
                f(*id);
            }
        });
        self.for_each_place(|place, _| {
            if let PlaceRoot::Local(id) = place.root {
                f(id);
            }
        });
        if let Inst::MakeClosure {
            stack_env: Some(env),
            ..
        } = self
        {
            f(*env);
        }
    }

    pub fn uses_local(&self, target: LocalId) -> bool {
        let mut found = false;
        self.for_each_local_use(|id| {
            if id == target {
                found = true;
            }
        });
        found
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

    pub fn for_each_operand(&self, mut f: impl FnMut(&Operand)) {
        for_each_term_operand_impl!(self, f);
    }

    pub fn for_each_operand_mut(&mut self, mut f: impl FnMut(&mut Operand)) {
        for_each_term_operand_impl!(self, f);
    }

    pub fn for_each_local_use(&self, mut f: impl FnMut(LocalId)) {
        self.for_each_operand(|op| {
            if let Operand::Local(id) = op {
                f(*id);
            }
        });
    }

    pub fn uses_local(&self, target: LocalId) -> bool {
        let mut found = false;
        self.for_each_local_use(|id| {
            if id == target {
                found = true;
            }
        });
        found
    }

    pub fn for_each_successor_mut(&mut self, mut f: impl FnMut(&mut BlockId)) {
        match self {
            Terminator::Jump(bb) => f(bb),
            Terminator::Branch {
                then_bb, else_bb, ..
            } => {
                f(then_bb);
                f(else_bb);
            }
            Terminator::Switch { arms, .. } => {
                for (_, bb) in arms {
                    f(bb);
                }
            }
            Terminator::Return(_) | Terminator::Unreachable => {}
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

fn fmt_list<T: fmt::Display>(f: &mut fmt::Formatter<'_>, items: &[T]) -> fmt::Result {
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            write!(f, ", ")?;
        }
        write!(f, "{item}")?;
    }
    Ok(())
}

impl fmt::Display for Inst {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Inst::Assign {
                dst,
                src,
                snapshot: true,
            } => write!(f, "{dst} = snap({src})"),
            Inst::Assign {
                dst,
                src,
                snapshot: false,
            } => write!(f, "{dst} = {src}"),
            Inst::ReadPlace {
                dst,
                src,
                snapshot: true,
            } => write!(f, "{dst} = snap({src})"),
            Inst::ReadPlace {
                dst,
                src,
                snapshot: false,
            } => write!(f, "{dst} = {src}"),
            Inst::WritePlace { dst, src } => write!(f, "{dst} = {src}"),
            Inst::CopyValue { dst, src, .. } => write!(f, "{dst} = copy({src})"),
            Inst::UnaryOp {
                dst, op, operand, ..
            } => write!(f, "{dst} = {op:?} {operand}"),
            Inst::Record { dst, fields, .. } => {
                write!(f, "{dst} = {{ ")?;
                for (i, (name, op)) in fields.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{name}: {op}")?;
                }
                write!(f, " }}")
            }
            Inst::EnumCase {
                dst, case, payload, ..
            } => match payload {
                Some(p) => write!(f, "{dst} = .{case}({p})"),
                None => write!(f, "{dst} = .{case}"),
            },
            Inst::EnumPayload {
                dst, subject, case, ..
            } => write!(f, "{dst} = payload({subject}, .{case})"),
            Inst::ArrayLit { dst, items, .. } => {
                write!(f, "{dst} = [")?;
                fmt_list(f, items)?;
                write!(f, "]")
            }
            Inst::StringLit { dst, bytes, .. } => {
                write!(f, "{dst} = {:?}", String::from_utf8_lossy(bytes))
            }
            Inst::MakeFnVal { dst, func, .. } => write!(f, "{dst} = fn @{func}"),
            Inst::MakeClosure {
                dst,
                func,
                captures,
                stack_env,
                ..
            } => {
                write!(f, "{dst} = closure @{func}(")?;
                fmt_list(f, captures)?;
                write!(f, ")")?;
                if let Some(env) = stack_env {
                    write!(f, " [stack:{env}]")?;
                }
                Ok(())
            }
            Inst::DropClosure { value, .. } => write!(f, "drop_closure({value})"),
            Inst::Intrinsic { dst, op, args, .. } => {
                if let Some(d) = dst {
                    write!(f, "{d} = ")?;
                }
                write!(f, "intrinsic.{op:?}(")?;
                fmt_list(f, args)?;
                write!(f, ")")
            }
            Inst::BufferOp {
                dst,
                op,
                args,
                checked,
                ..
            } => {
                if let Some(d) = dst {
                    write!(f, "{d} = ")?;
                }
                write!(f, "buffer.{op:?}")?;
                if !checked {
                    write!(f, ".unchecked")?;
                }
                write!(f, "(")?;
                fmt_list(f, args)?;
                write!(f, ")")
            }
            Inst::Call {
                dst, callee, args, ..
            } => {
                if let Some(d) = dst {
                    write!(f, "{d} = ")?;
                }
                write!(f, "call @{callee}(")?;
                fmt_list(f, args)?;
                write!(f, ")")
            }
            Inst::CallIndirect {
                dst, callee, args, ..
            } => {
                if let Some(d) = dst {
                    write!(f, "{d} = ")?;
                }
                write!(f, "call_indirect {callee}(")?;
                fmt_list(f, args)?;
                write!(f, ")")
            }
        }
    }
}

impl fmt::Display for Terminator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Terminator::Jump(bb) => write!(f, "jmp {bb}"),
            Terminator::Branch {
                cond,
                then_bb,
                else_bb,
            } => write!(f, "br {cond} ? {then_bb} : {else_bb}"),
            Terminator::Switch { subject, arms, .. } => {
                write!(f, "switch {subject} [")?;
                for (i, (case, bb)) in arms.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, ".{case} => {bb}")?;
                }
                write!(f, "]")
            }
            Terminator::Return(Some(v)) => write!(f, "ret {v}"),
            Terminator::Return(None) => write!(f, "ret"),
            Terminator::Unreachable => write!(f, "unreachable"),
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
                writeln!(f, "    {inst}")?;
            }
            writeln!(f, "    {}", bb.term)?;
        }
        writeln!(f, "}}")
    }
}
