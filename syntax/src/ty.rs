// Invalid, Struct, ALias,  and in the future, Class will not make it to codegen stage

use errors::{FileId, SimpleSpan};
use symbols::interner::Symbol;

use crate::ast::{Function, Literal, Prototype, UncompiledProtocol};

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct ProtocolType {
    pub associated_types: Vec<Symbol>,
    pub name: Symbol,
    pub methods: Vec<Rc<FunctionType>>,
}

impl From<UncompiledProtocol> for ProtocolType {
    fn from(uncompiled_protocol: UncompiledProtocol) -> Self {
        let methods = uncompiled_protocol
            .methods
            .iter()
            .map(|p| Rc::new(p.borrow().function_type(None)))
            .collect();

        Self {
            name: uncompiled_protocol.name,
            associated_types: uncompiled_protocol.associated_types,
            methods,
        }
    }
}
use crate::ty;
use crate::type_provider::TypeStorage;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

pub type TypeId = usize;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
/// Represents the compiler's fundamental primitive types, directly mapping to LLVM types.
/// These are not directly exposed to the Real-Lang user.
pub enum BuiltinType {
    Int(u32),   // e.g., Builtin.Int32, Builtin.Int64
    Float(u32), // e.g., Builtin.Float32, Builtin.Float64
    Bool,       // Builtin.Bool
    RawPointer, // Builtin.RawPointer (e.g., for String data, Array buffers)
    Void,       // For functions that return nothing
}

/// Represents types from the Real-Lang standard library (e.g., Int, Float, String, Array).
/// These are Real-Lang structs that wrap Builtin types or manage complex data structures.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum StandardLibraryType {
    Int(BuiltinType),   // Real-Lang's Int, wrapping a Builtin.Int
    Float(BuiltinType), // Real-Lang's Float, wrapping a Builtin.Float
    Bool,
    String, // Real-Lang's String type
            // Add other standard library types here as needed (e.g., Array, Dictionary)
}

#[derive(Clone, PartialEq, Eq)]
pub enum TypeKind {
    // Compiler primitive types
    Builtin(BuiltinType),
    // Standard Library types (e.g., Int, Float, String)
    StandardLibrary(StandardLibraryType),

    // Existing types
    Array(TypeId), // Array now holds TypeId directly
    Tuple(Vec<TypeId>),
    Nil, // Represents the absence of a value, similar to Void for expressions

    // Represents a literal whose concrete type has not yet been determined.
    UnresolvedLiteral(LiteralType),

    // Complex types
    CompositeDefinition(Rc<RefCell<CompositeType>>),
    CompositeInstance(Rc<RefCell<CompositeType>>),
    GenericInstance(TypeId, Vec<TypeId>),
    Protocol(Rc<RefCell<ProtocolType>>),

    // Function type
    Function(Rc<FunctionType>),
    Callable(Vec<TypeId>, TypeId),

    // Alias or invalid types
    Named(Symbol),
    Access(TypeId, Symbol),
    Unknown,
    Invalid,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum LiteralType {
    Str,
    Int,
    Float,
    Bool,
    Nil,
}

impl From<ty::Literal> for LiteralType {
    fn from(value: ty::Literal) -> Self {
        match value {
            Literal::Str(_) => Self::Str,
            Literal::Int(_) => Self::Int,
            Literal::Float(_) => Self::Float,
            Literal::Bool(_) => Self::Bool,
            Literal::Nil => Self::Nil,
        }
    }
}

impl Hash for TypeKind {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::Builtin(b) => b.hash(state),
            Self::StandardLibrary(s) => s.hash(state),
            Self::Array(inner) => inner.hash(state),
            Self::Tuple(inner) => inner.hash(state),
            Self::Nil => "Nil".hash(state),
            Self::CompositeDefinition(c) => c.borrow().hash(state),
            Self::CompositeInstance(c) => c.borrow().hash(state),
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
            Self::Unknown => "Unknown".hash(state),
            Self::Invalid => "Invalid".hash(state),
            Self::UnresolvedLiteral(lit) => lit.hash(state),
            Self::Protocol(p) => p.borrow().hash(state),
        }
    }
}

impl TypeKind {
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

    pub fn is_composite_instance(&self) -> bool {
        matches!(self, TypeKind::CompositeInstance(_))
    }

    pub fn or<'a>(&'a self, other: &'a Self) -> &'a Self {
        if *self == Self::Invalid || *self == Self::Unknown {
            other
        } else {
            self
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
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

impl From<crate::ast::UncompiledCompositeType> for CompositeType {
    fn from(ast_composite_type: crate::ast::UncompiledCompositeType) -> Self {
        CompositeType {
            cases: ast_composite_type.cases.clone(),
            name: ast_composite_type.name,
            template: ast_composite_type
                .generic_params
                .is_some()
                .then_some(ast_composite_type),
            fields: Vec::new(),
            methods: Vec::new(),
            parent: None,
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
    pub parent: Option<Rc<Self>>,
    pub conformances: Vec<Rc<RefCell<ProtocolType>>>,
    pub template: Option<crate::ast::UncompiledCompositeType>,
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

pub trait ConvertFunctionType {
    fn function_type(&self, parent: Option<Rc<RefCell<CompositeType>>>) -> FunctionType;
}

impl ConvertFunctionType for Prototype {
    fn function_type(&self, parent: Option<Rc<RefCell<CompositeType>>>) -> FunctionType {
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

impl ConvertFunctionType for Function {
    fn function_type(&self, parent: Option<Rc<RefCell<CompositeType>>>) -> FunctionType {
        self.prototype.function_type(parent)
    }
}

impl std::fmt::Display for BuiltinType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BuiltinType::Int(size) => write!(f, "Int{}", size),
            BuiltinType::Float(size) => write!(f, "Float{}", size),
            BuiltinType::Bool => write!(f, "Bool"),
            BuiltinType::RawPointer => write!(f, "RawPointer"),
            BuiltinType::Void => write!(f, "Void"),
        }
    }
}

impl std::fmt::Display for StandardLibraryType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StandardLibraryType::Int(b) => write!(f, "Int.{}", b),
            StandardLibraryType::Float(b) => write!(f, "Float.{}", b),
            StandardLibraryType::String => write!(f, "String"),
            StandardLibraryType::Bool => write!(f, "Bool"),
        }
    }
}

impl std::fmt::Display for Type {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // This will only print the TypeId, not the resolved TypeKind
        write!(f, "Type(id: {})", self.id)
    }
}

impl fmt::Debug for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Type")
            .field("id", &self.id)
            .field("span", &self.span)
            .finish()
    }
}

impl std::fmt::Display for FunctionType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let params: Vec<String> = self
            .params
            .iter()
            .map(|(s, t)| format!("{}: {}", s, t))
            .collect();
        write!(f, "fn({}) -> {}", params.join(", "), self.return_type)
    }
}

// For TypeKind, it's more complex. We can't resolve TypeIds here.
// So, for Array(TypeId) or Access(TypeId, Symbol), we'll just print the TypeId.
impl std::fmt::Display for TypeKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Builtin(b) => write!(f, "Builtin.{}", b),
            Self::StandardLibrary(s) => write!(f, "StandardLibrary.{}", s),
            Self::Array(inner_id) => write!(f, "Array<TypeId({})>", inner_id),
            Self::Tuple(inner_ids) => write!(
                f,
                "({})",
                inner_ids
                    .iter()
                    .map(|id| format!("TypeId({})", id))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Self::Nil => write!(f, "Nil"),
            Self::CompositeDefinition(c) => write!(f, "Struct {}", c.borrow().name),
            Self::CompositeInstance(c) => write!(f, "StructInstance {}", c.borrow().name),
            Self::GenericInstance(base, args) => write!(
                f,
                "TypeId({})<{}>",
                base,
                args.iter()
                    .map(|id| format!("TypeId({})", id))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Self::Function(func) => {
                write!(f, "{}", func)
            }
            Self::Callable(..) => write!(f, "function value"),
            Self::Named(s) => write!(f, "{}", s),
            Self::Access(obj_id, field) => write!(f, "TypeId({}).{}", obj_id, field),
            Self::Unknown => write!(f, "Unknown"),
            Self::Invalid => write!(f, "Invalid"),
            Self::UnresolvedLiteral(lit) => write!(f, "UnresolvedLiteral({:?})", lit),
            Self::Protocol(p) => write!(f, "Protocol {}", p.borrow().name),
        }
    }
}

impl fmt::Debug for TypeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Similar to Display, but using debug formatting for internal types
        match self {
            Self::Builtin(b) => f.debug_tuple("Builtin").field(b).finish(),
            Self::StandardLibrary(s) => f.debug_tuple("StandardLibrary").field(s).finish(),
            Self::Array(inner_id) => f.debug_tuple("Array").field(inner_id).finish(),
            Self::Tuple(inner_ids) => f.debug_tuple("Tuple").field(inner_ids).finish(),
            Self::Nil => write!(f, "Nil"),
            Self::CompositeDefinition(c) => f.debug_tuple("CompositeDefinition").field(c).finish(),
            Self::CompositeInstance(c) => f.debug_tuple("CompositeInstance").field(c).finish(),
            Self::GenericInstance(base, args) => f
                .debug_tuple("GenericInstance")
                .field(base)
                .field(args)
                .finish(),
            Self::Function(func) => f.debug_tuple("Function").field(func).finish(),
            Self::Callable(params, ret) => {
                f.debug_tuple("Callable").field(params).field(ret).finish()
            }
            Self::Named(s) => f.debug_tuple("Named").field(s).finish(),
            Self::Access(obj_id, field) => {
                f.debug_tuple("Access").field(obj_id).field(field).finish()
            }
            Self::Unknown => write!(f, "Unknown"),
            Self::Invalid => write!(f, "Invalid"),
            Self::UnresolvedLiteral(lit) => write!(f, "UnresolvedLiteral({:?})", lit),
            Self::Protocol(p) => f.debug_tuple("Protocol").field(p).finish(),
        }
    }
}
