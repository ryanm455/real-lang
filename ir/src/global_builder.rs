use std::fmt::Display;
use std::hash::{Hash, Hasher};
use std::{collections::HashMap, fmt, rc::Rc};

use symbols::interner::Symbol;
use syntax::type_provider::TypeStorage;

use crate::builder::IrBuilder;
use errors::{FileId, IRError, Located, SimpleSpan};
use syntax::ty::{BuiltinType, FunctionType as SyntaxFunctionType, StandardLibraryType};

pub type IrFunctionRef = Symbol;

#[derive(Clone, Debug, PartialEq)]
pub enum IrType {
    // Compiler primitive types
    Builtin(BuiltinType),
    // Standard Library types (e.g., Int, Float, String)
    StandardLibrary(StandardLibraryType),

    // Existing types
    Array(Rc<Self>),
    Nil,

    // Complex types
    Record(Vec<(Symbol, Self)>),

    // Function type
    Function(Rc<IrFunctionType>),
}

impl Display for IrType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IrType::Builtin(builtin_type) => write!(f, "Builtin.{}", builtin_type),
            IrType::StandardLibrary(standard_library_type) => {
                write!(f, "StandardLibrary.{}", standard_library_type)
            }
            IrType::Array(ir_type) => write!(f, "{}[]", ir_type),
            IrType::Nil => write!(f, "Nil"),
            IrType::Record(items) => write!(
                f,
                "{{ {} }}",
                items
                    .iter()
                    .map(|s| format!("{}: {}", s.0, s.1))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            IrType::Function(ir_function_type) => write!(f, "{}", ir_function_type.as_ref()),
        }
    }
}

impl Eq for IrType {}

impl Hash for IrType {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            IrType::Builtin(b) => b.hash(state),
            IrType::StandardLibrary(s) => s.hash(state),
            IrType::Array(v) => v.hash(state),
            IrType::Nil => "Nil".hash(state),
            IrType::Record(c) => c.hash(state),
            IrType::Function(f) => f.hash(state),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct IrFunctionType {
    pub params: Vec<(Symbol, IrType)>,
    pub return_type: IrType,
}

impl IrFunctionType {
    fn from_fn(item: &SyntaxFunctionType, type_store: &TypeStorage) -> Self {
        IrFunctionType {
            params: item
                .params
                .iter()
                .map(|(s, t)| (*s, IrType::from_type(t.get_kind(type_store), type_store)))
                .collect(),
            return_type: IrType::from_type(item.return_type.get_kind(type_store), type_store),
        }
    }
}

impl IrType {
    pub fn from_type(item: &syntax::ty::TypeKind, type_store: &TypeStorage) -> Self {
        match item {
            syntax::ty::TypeKind::Builtin(b) => Self::Builtin(b.clone()),
            syntax::ty::TypeKind::StandardLibrary(s) => Self::StandardLibrary(s.clone()),
            syntax::ty::TypeKind::Array(v) => {
                Self::Array(Rc::new(IrType::from_type(type_store.get(*v), type_store)))
            }
            syntax::ty::TypeKind::Nil => Self::Nil,
            syntax::ty::TypeKind::CompositeDefinition(composite_type) => Self::Record(
                composite_type
                    .borrow()
                    .fields
                    .iter()
                    .map(|f| (f.0, IrType::from_type(f.1.get_kind(type_store), type_store)))
                    .collect::<Vec<(Symbol, IrType)>>(),
            ),
            syntax::ty::TypeKind::CompositeInstance(composite_type) => Self::Record(
                composite_type
                    .borrow()
                    .fields
                    .iter()
                    .map(|f| (f.0, IrType::from_type(f.1.get_kind(type_store), type_store)))
                    .collect::<Vec<(Symbol, IrType)>>(),
            ),
            syntax::ty::TypeKind::Function(function_type) => Self::Function(Rc::new(
                IrFunctionType::from_fn(function_type.as_ref(), type_store),
            )),
            syntax::ty::TypeKind::Tuple(tuple) => Self::Record(
                tuple
                    .iter()
                    .enumerate()
                    .map(|(i, ty)| {
                        (
                            Symbol::intern(format!("{}", i).as_str()),
                            IrType::from_type(type_store.get(*ty), type_store),
                        )
                    })
                    .collect::<Vec<_>>(),
            ),
            i => {
                unreachable!("{} should be resolved before IR generation", i)
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct IrPrototype {
    pub name: Symbol,
    pub args: Vec<(Symbol, IrType)>,
    pub ty: IrType,
    pub is_pub: bool,
    pub is_extern: bool,
}

impl fmt::Display for IrPrototype {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let args = self
            .args
            .iter()
            .map(|(s, t)| format!("{}: {}", s, t))
            .collect::<Vec<_>>()
            .join(", ");
        if self.is_pub {
            write!(f, "pub ")?;
        }
        if self.is_extern {
            write!(f, "extern ")?;
        }
        write!(f, "fn {}({}) -> {}", self.name, args, self.ty)
    }
}

#[derive(Debug)]
pub struct IrGlobalVarWrapper(pub Symbol, pub IrType);

impl IrGlobalVarWrapper {
    pub fn from_global(item: syntax::ast::GlobalDecl, type_store: &TypeStorage) -> Self {
        IrGlobalVarWrapper(
            item.0,
            IrType::from_type(item.1.get_kind(type_store), type_store),
        )
    }
}

impl fmt::Display for IrGlobalVarWrapper {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "let {}: {}", self.0.as_str(), self.1)
    }
}

pub struct IrFunction<Ir> {
    builder: IrBuilder<Ir>,
    prototype: IrPrototype,
    name: Symbol,
    sealed: bool,
}

impl<Ir: fmt::Display> fmt::Display for IrFunction<Ir> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.builder.get_num_blocks() == 0 {
            write!(f, "{}", self.prototype)
        } else {
            write!(
                f,
                "{} {{
{}\n}}",
                self.prototype, self.builder
            )
        }
    }
}

impl fmt::Display for IrFunctionType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let params = self
            .params
            .iter()
            .map(|p| format!("{}: {}", p.0, p.1))
            .collect::<Vec<_>>()
            .join(", ");

        write!(f, "{} -> {}", params, self.return_type)
    }
}

impl<Ir: fmt::Display> IrFunction<Ir> {
    pub fn new(prototype: IrPrototype, file_id: FileId) -> Self {
        Self {
            builder: IrBuilder::<Ir>::new(file_id),
            name: Symbol::intern("function").fresh(),
            sealed: false,
            prototype,
        }
    }

    pub fn seal_function(&mut self) {
        self.sealed = true;
    }

    pub fn is_function_sealed(&self) -> bool {
        self.sealed
    }

    pub fn get_builder(&mut self) -> &mut IrBuilder<Ir> {
        &mut self.builder
    }
}

pub struct GlobalBuilder<Ir> {
    global_vars: Vec<IrGlobalVarWrapper>,
    pos: Option<Symbol>,
    functions: HashMap<Symbol, IrFunction<Ir>>,
    file_id: FileId,
}

impl<Ir: fmt::Display> fmt::Display for GlobalBuilder<Ir> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "GLOBAL VARS")?;

        for var in &self.global_vars {
            writeln!(f, "{}", var)?;
        }

        writeln!(f, "FUNCTIONS")?;

        let mut functions: Vec<_> = self.functions.values().collect();
        functions.sort_by_key(|f| f.name.as_str());
        for func in functions {
            writeln!(f, "{}", func)?;
        }

        Ok(())
    }
}

impl<Ir: fmt::Display> GlobalBuilder<Ir> {
    pub fn new(file_id: FileId) -> Self {
        Self {
            pos: None,
            functions: HashMap::new(),
            global_vars: Vec::new(),
            file_id,
        }
    }

    pub fn get_function(
        &self,
        function: IrFunctionRef,
    ) -> Result<&IrFunction<Ir>, Located<IRError>> {
        if let Some(function) = self.functions.get(&function) {
            Ok(function)
        } else {
            Err(Located::new(
                IRError::InvalidIR {
                    message: "Function does not exist!".to_string(),
                },
                SimpleSpan::new(0, 0, self.file_id),
            ))
        }
    }

    fn get_function_mut(
        &mut self,
        function: IrFunctionRef,
    ) -> Result<&mut IrFunction<Ir>, Located<IRError>> {
        if let Some(function) = self.functions.get_mut(&function) {
            Ok(function)
        } else {
            Err(Located::new(
                IRError::InvalidIR {
                    message: "Function does not exist!".to_string(),
                },
                SimpleSpan::new(0, 0, self.file_id),
            ))
        }
    }

    pub fn get_current_builder(&mut self) -> Result<&mut IrBuilder<Ir>, Located<IRError>> {
        Ok(self
            .pos
            .and_then(|p| self.functions.get_mut(&p))
            .ok_or_else(|| {
                Located::new(
                    IRError::InvalidIR {
                        message: "No current function to get builder".to_string(),
                    },
                    SimpleSpan::new(0, 0, self.file_id),
                )
            })?
            .get_builder())
    }

    pub fn current_function(&self) -> Option<IrFunctionRef> {
        self.pos
    }

    pub fn create_function(&mut self, prototype: IrPrototype) -> IrFunctionRef {
        let function = IrFunction::<Ir>::new(prototype, self.file_id);

        let function_name = function.name;

        self.functions.insert(function.name, function);

        function_name
    }

    pub fn switch_to_function(&mut self, function: IrFunctionRef) {
        self.pos = Some(function);
    }

    pub fn seal_function(&mut self, function: IrFunctionRef) -> Result<(), Located<IRError>> {
        self.get_function_mut(function)?.seal_function();
        Ok(())
    }

    pub fn declare_global_var(&mut self, global_var: IrGlobalVarWrapper) {
        self.global_vars.push(global_var);
    }

    pub fn export(&mut self) -> Vec<IrFunction<Ir>> {
        self.functions.drain().map(|f| f.1).collect()
    }
}
