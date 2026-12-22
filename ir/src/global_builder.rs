use std::fmt::{self, Display};
use std::{collections::HashMap, rc::Rc};

use symbols::interner::Symbol;
use syntax::ty::{BuiltinType, FunctionType as SyntaxFunctionType, TypeKind};
use syntax::type_provider::TypeStorage;

use crate::builder::IrBuilder;
use crate::invalid_ir;
use errors::{FileId, IRError, Located, SimpleSpan};

pub type IrFunctionRef = Symbol;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum IrType {
    Builtin(BuiltinType),
    Nil,
    Record(Vec<(Symbol, Self)>),
    Function(Rc<IrFunctionType>),
}

pub(crate) fn fmt_named<T: Display>(f: &mut fmt::Formatter<'_>, items: &[(Symbol, T)]) -> fmt::Result {
    for (i, (name, ty)) in items.iter().enumerate() {
        if i > 0 {
            f.write_str(", ")?;
        }
        write!(f, "{name}: {ty}")?;
    }
    Ok(())
}

impl Display for IrType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IrType::Builtin(b) => write!(f, "Builtin.{b}"),
            IrType::Nil => f.write_str("Nil"),
            IrType::Record(items) => {
                f.write_str("{ ")?;
                fmt_named(f, items)?;
                f.write_str(" }")
            }
            IrType::Function(ft) => write!(f, "{ft}"),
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
    pub fn from_type(item: &TypeKind, type_store: &TypeStorage) -> Self {
        match item {
            TypeKind::Builtin(b) => Self::Builtin(b.clone()),
            TypeKind::Nil => Self::Nil,
            TypeKind::CompositeDefinition(def) | TypeKind::CompositeInstance(def) => Self::Record(
                def.borrow()
                    .fields
                    .iter()
                    .map(|(name, ty, _)| {
                        (*name, IrType::from_type(ty.get_kind(type_store), type_store))
                    })
                    .collect(),
            ),
            TypeKind::Function(ft) => Self::Function(Rc::new(IrFunctionType::from_fn(ft, type_store))),
            TypeKind::Tuple(tuple) => Self::Record(
                tuple
                    .iter()
                    .enumerate()
                    .map(|(i, ty)| {
                        (
                            Symbol::intern(&i.to_string()),
                            IrType::from_type(type_store.get(*ty), type_store),
                        )
                    })
                    .collect(),
            ),
            i => unreachable!("{i} should be resolved before IR generation"),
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

impl Display for IrPrototype {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_pub {
            f.write_str("pub ")?;
        }
        if self.is_extern {
            f.write_str("extern ")?;
        }
        write!(f, "fn {}(", self.name)?;
        fmt_named(f, &self.args)?;
        write!(f, ") -> {}", self.ty)
    }
}

#[derive(Debug)]
pub struct IrGlobalVarWrapper(pub Symbol, pub IrType);

impl IrGlobalVarWrapper {
    pub fn from_global(item: syntax::ast::GlobalDecl, type_store: &TypeStorage) -> Self {
        Self(
            item.0,
            IrType::from_type(item.1.get_kind(type_store), type_store),
        )
    }
}

impl Display for IrGlobalVarWrapper {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "let {}: {}", self.0.as_str(), self.1)
    }
}

pub struct IrFunction<Ir> {
    builder: IrBuilder<Ir>,
    prototype: IrPrototype,
    name: Symbol,
}

impl<Ir: Display> Display for IrFunction<Ir> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.builder.get_num_blocks() == 0 {
            write!(f, "{}", self.prototype)
        } else {
            write!(f, "{} {{\n{}\n}}", self.prototype, self.builder)
        }
    }
}

impl Display for IrFunctionType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt_named(f, &self.params)?;
        write!(f, " -> {}", self.return_type)
    }
}

impl<Ir: Display> IrFunction<Ir> {
    pub fn new(prototype: IrPrototype, file_id: FileId) -> Self {
        Self {
            builder: IrBuilder::<Ir>::new(file_id),
            name: Symbol::intern("function").fresh(),
            prototype,
        }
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

impl<Ir: Display> Display for GlobalBuilder<Ir> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "GLOBAL VARS")?;
        for var in &self.global_vars {
            writeln!(f, "{var}")?;
        }
        writeln!(f, "FUNCTIONS")?;
        let mut functions: Vec<_> = self.functions.values().collect();
        functions.sort_by_key(|func| func.name.as_str());
        for func in functions {
            writeln!(f, "{func}")?;
        }
        Ok(())
    }
}

impl<Ir: Display> GlobalBuilder<Ir> {
    pub fn new(file_id: FileId) -> Self {
        Self {
            pos: None,
            functions: HashMap::new(),
            global_vars: Vec::new(),
            file_id,
        }
    }

    pub fn get_current_builder(&mut self) -> Result<&mut IrBuilder<Ir>, Located<IRError>> {
        Ok(self
            .pos
            .and_then(|p| self.functions.get_mut(&p))
            .ok_or_else(|| {
                invalid_ir(
                    SimpleSpan::new(0, 0, self.file_id),
                    "No current function to get builder",
                )
            })?
            .get_builder())
    }

    pub fn create_function(&mut self, prototype: IrPrototype) -> IrFunctionRef {
        let function = IrFunction::<Ir>::new(prototype, self.file_id);
        let name = function.name;
        self.functions.insert(name, function);
        name
    }

    pub fn switch_to_function(&mut self, function: IrFunctionRef) {
        self.pos = Some(function);
    }

    pub fn declare_global_var(&mut self, global_var: IrGlobalVarWrapper) {
        self.global_vars.push(global_var);
    }
}
