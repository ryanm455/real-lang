// Invalid, Struct, Alias, and in the future, Class will not make it to codegen stage

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::mem::discriminant;
use std::rc::Rc;

use errors::{FileId, SimpleSpan};
use symbols::interner::Symbol;

use crate::ast::{Prototype, UncompiledCompositeType, UncompiledProtocol};
use crate::type_provider::TypeStorage;

pub type TypeId = usize;

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct ProtocolType {
    pub associated_types: Vec<Symbol>,
    pub name: Symbol,
    pub methods: Vec<Rc<FunctionType>>,
}

impl From<UncompiledProtocol> for ProtocolType {
    fn from(protocol: UncompiledProtocol) -> Self {
        let methods = protocol
            .methods
            .iter()
            .map(|p| Rc::new(p.borrow().function_type(None)))
            .collect();

        Self {
            name: protocol.name,
            associated_types: protocol.associated_types,
            methods,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
/// Compiler primitive types, not directly exposed to the Real-Lang user.
pub enum BuiltinType {
    Int(u32),
    Float(u32),
    Bool,
    RawPointer,
    Void,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TypeKind {
    Builtin(BuiltinType),
    Tuple(Vec<TypeId>),
    Nil,
    UnresolvedLiteral(LiteralType),
    CompositeDefinition(Rc<RefCell<CompositeType>>),
    CompositeInstance(Rc<RefCell<CompositeType>>),
    GenericInstance(TypeId, Vec<TypeId>),
    Protocol(Rc<RefCell<ProtocolType>>),
    Function(Rc<FunctionType>),
    Callable(Vec<TypeId>, TypeId),
    Named(Symbol),
    Access(TypeId, Symbol),
    Unknown,
    Invalid,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum LiteralType {
    Int,
    Float,
    Bool,
}

impl Hash for TypeKind {
    fn hash<H: Hasher>(&self, state: &mut H) {
        discriminant(self).hash(state);
        match self {
            Self::Builtin(b) => b.hash(state),
            Self::Tuple(inner) => inner.hash(state),
            Self::CompositeDefinition(c) | Self::CompositeInstance(c) => c.borrow().hash(state),
            Self::GenericInstance(base, args) => {
                base.hash(state);
                args.hash(state);
            }
            Self::Function(f) => f.hash(state),
            Self::Callable(params, ret) => {
                params.hash(state);
                ret.hash(state);
            }
            Self::Named(s) => s.hash(state),
            Self::Access(obj, field) => {
                obj.hash(state);
                field.hash(state);
            }
            Self::UnresolvedLiteral(lit) => lit.hash(state),
            Self::Protocol(p) => p.borrow().hash(state),
            Self::Nil | Self::Unknown | Self::Invalid => {}
        }
    }
}

impl TypeKind {
    pub fn composite(&self) -> Option<&Rc<RefCell<CompositeType>>> {
        match self {
            Self::CompositeDefinition(def) | Self::CompositeInstance(def) => Some(def),
            _ => None,
        }
    }

    pub fn for_each_child(&self, mut f: impl FnMut(TypeId)) {
        match self {
            Self::Access(id, _) => f(*id),
            Self::Tuple(ids) => ids.iter().copied().for_each(f),
            Self::GenericInstance(base, args) => {
                f(*base);
                args.iter().copied().for_each(f);
            }
            Self::Callable(params, ret) => {
                params.iter().copied().for_each(&mut f);
                f(*ret);
            }
            _ => {}
        }
    }

    pub fn try_map_children<E>(
        &self,
        mut f: impl FnMut(TypeId) -> Result<TypeId, E>,
    ) -> Result<Option<Self>, E> {
        Ok(Some(match self {
            Self::Access(id, field) => Self::Access(f(*id)?, *field),
            Self::Tuple(ids) => Self::Tuple(ids.iter().copied().map(f).collect::<Result<_, _>>()?),
            Self::GenericInstance(base, args) => Self::GenericInstance(
                f(*base)?,
                args.iter().copied().map(f).collect::<Result<_, _>>()?,
            ),
            Self::Callable(params, ret) => Self::Callable(
                params
                    .iter()
                    .copied()
                    .map(&mut f)
                    .collect::<Result<_, _>>()?,
                f(*ret)?,
            ),
            _ => return Ok(None),
        }))
    }

    pub fn signature(&self, span: SimpleSpan) -> Option<Rc<FunctionType>> {
        match self {
            Self::Function(def) => Some(def.clone()),
            Self::Callable(params, result) => Some(Rc::new(FunctionType {
                modes: vec![crate::ast::ParamMode::Borrow; params.len()],
                borrows_result: false,
                buffer_op: None,
                params: params
                    .iter()
                    .enumerate()
                    .map(|(i, &id)| (Symbol::intern(&i.to_string()), Type::new(id, span)))
                    .collect(),
                return_type: Type::new(*result, span),
                is_static: true,
                is_pub: false,
                parent: None,
                name: Symbol::intern("fn"),
            })),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Type {
    id: TypeId,
    pub span: SimpleSpan,
}

impl Type {
    pub fn new(id: TypeId, span: SimpleSpan) -> Self {
        Self { id, span }
    }

    pub fn new_dummy(id: TypeId, file_id: FileId) -> Self {
        Self {
            id,
            span: SimpleSpan::dummy(file_id),
        }
    }

    pub fn get_id(&self) -> TypeId {
        self.id
    }

    pub fn get_kind<'a>(&self, type_store: &'a TypeStorage) -> &'a TypeKind {
        type_store.get(self.id)
    }
}

impl From<UncompiledCompositeType> for CompositeType {
    fn from(ast_composite_type: UncompiledCompositeType) -> Self {
        CompositeType {
            cases: ast_composite_type.cases.clone(),
            name: ast_composite_type.name,
            template: ast_composite_type
                .generic_params
                .is_some()
                .then_some(ast_composite_type),
            fields: Vec::new(),
            methods: Vec::new(),
            types: HashMap::new(),
            conformances: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct CompositeType {
    /// Declaration order determines the tag. Only payload cases have fields.
    pub cases: Vec<Symbol>,
    pub name: Symbol,
    pub fields: Vec<(Symbol, Type, bool)>,
    pub methods: Vec<(Symbol, Rc<FunctionType>)>,
    pub types: HashMap<Symbol, Type>,
    pub conformances: Vec<Rc<RefCell<ProtocolType>>>,
    pub template: Option<UncompiledCompositeType>,
}

impl CompositeType {
    pub fn has_destructor(&self) -> bool {
        self.conformances
            .iter()
            .any(|protocol| protocol.borrow().name.as_str() == "Drop")
    }
}

impl Hash for CompositeType {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.name.hash(state);
    }
}

impl Eq for CompositeType {}

impl PartialEq for CompositeType {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

/// Memory intrinsics retain the resolved element type through desugaring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufferOp {
    Allocate,
    Retain,
    Release,
    IsUnique,
    Copy,
    MoveWithin,
    CheckRange,
    Load,
    Take,
    Store,
    Free,
    Destroy,
    SizeOf,
    NeedsDrop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionType {
    pub modes: Vec<crate::ast::ParamMode>,
    pub borrows_result: bool,
    pub buffer_op: Option<(BufferOp, Type)>,
    pub params: Vec<(Symbol, Type)>,
    pub return_type: Type,
    pub is_static: bool,
    pub is_pub: bool,
    pub parent: Option<Rc<RefCell<CompositeType>>>,
    pub name: Symbol,
}

impl Hash for FunctionType {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.modes.hash(state);
        self.params.hash(state);
        self.return_type.hash(state);
    }
}

impl Prototype {
    pub fn function_type(&self, parent: Option<Rc<RefCell<CompositeType>>>) -> FunctionType {
        FunctionType {
            modes: self.modes.clone(),
            borrows_result: false,
            buffer_op: None,
            params: self.args.clone(),
            return_type: self.ty,
            is_static: self.is_static,
            is_pub: self.is_pub,
            name: self.name,
            parent,
        }
    }
}

impl fmt::Display for BuiltinType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BuiltinType::Int(size) => write!(f, "Int{size}"),
            BuiltinType::Float(size) => write!(f, "Float{size}"),
            BuiltinType::Bool => f.write_str("Bool"),
            BuiltinType::RawPointer => f.write_str("RawPointer"),
            BuiltinType::Void => f.write_str("Void"),
        }
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Type(id: {})", self.id)
    }
}

impl fmt::Display for FunctionType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("fn(")?;
        for (i, (s, t)) in self.params.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{s}: {t}")?;
        }
        write!(f, ") -> {}", self.return_type)
    }
}

fn fmt_type_ids(f: &mut fmt::Formatter<'_>, ids: &[TypeId]) -> fmt::Result {
    for (i, id) in ids.iter().enumerate() {
        if i > 0 {
            f.write_str(", ")?;
        }
        write!(f, "TypeId({id})")?;
    }
    Ok(())
}

impl fmt::Display for TypeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Builtin(b) => write!(f, "Builtin.{b}"),
            Self::Tuple(ids) => {
                f.write_str("(")?;
                fmt_type_ids(f, ids)?;
                f.write_str(")")
            }
            Self::Nil => f.write_str("Nil"),
            Self::CompositeDefinition(c) => write!(f, "Struct {}", c.borrow().name),
            Self::CompositeInstance(c) => write!(f, "StructInstance {}", c.borrow().name),
            Self::GenericInstance(base, args) => {
                write!(f, "TypeId({base})<")?;
                fmt_type_ids(f, args)?;
                f.write_str(">")
            }
            Self::Function(func) => write!(f, "{func}"),
            Self::Callable(..) => f.write_str("function value"),
            Self::Named(s) => write!(f, "{s}"),
            Self::Access(obj_id, field) => write!(f, "TypeId({obj_id}).{field}"),
            Self::Unknown => f.write_str("Unknown"),
            Self::Invalid => f.write_str("Invalid"),
            Self::UnresolvedLiteral(lit) => write!(f, "UnresolvedLiteral({lit:?})"),
            Self::Protocol(p) => write!(f, "Protocol {}", p.borrow().name),
        }
    }
}
