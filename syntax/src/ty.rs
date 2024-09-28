// Invalid, Struct, ALias,  and in the future, Class will not make it to codegen stage

use symbols::interner::Symbol;

use crate::ast::{Function, Prototype};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub enum Type {
    // Primitive types
    Int,
    Float,
    String,
    Nil,
    Char,
    Bool,
    Array(Rc<Self>),

    // Complex types
    CompositeDefinition(Rc<CompositeType>),
    CompositeInstance(Rc<CompositeType>),

    // Function type
    Function(Rc<FunctionType>),

    // Alias or invalid types
    Named(Symbol),
    Unknown,
    Invalid,
}

impl Type {
    pub fn or<'a>(&'a self, other: &'a Self) -> &'a Self {
        if *self == Type::Invalid || *self == Type::Unknown {
            other
        } else {
            self
        }
    }
}

#[derive(Clone, Debug)]
pub struct CompositeType {
    pub name: Symbol,
    pub fields: Vec<(Symbol, Type, bool)>,
    pub methods: Vec<(Symbol, Rc<FunctionType>)>,
    pub parent: Option<Rc<Self>>,
}

impl PartialEq for CompositeType {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FunctionType {
    pub params: Vec<(Symbol, Type)>,
    pub return_type: Type,
}

pub trait ConvertFunctionType {
    fn function_type(&self) -> FunctionType;
}

impl ConvertFunctionType for Prototype {
    fn function_type(&self) -> FunctionType {
        FunctionType {
            params: self.args.clone(),
            return_type: self.ty.clone(),
        }
    }
}

impl ConvertFunctionType for Function {
    fn function_type(&self) -> FunctionType {
        self.prototype.function_type()
    }
}

impl Type {
    pub fn composite_field_unchecked(&self) -> &[(Symbol, Type, bool)] {
        match self {
            Self::CompositeDefinition(c) => &c.fields,
            Self::CompositeInstance(c) => &c.fields,
            _ => panic!("Expected record type!"),
        }
    }

    pub fn is_complete(&self) -> bool {
        !matches!(self, Self::Named(_) | Self::Invalid)
    }

    pub fn will_make_it_to_codegen(&self) -> bool {
        match self {
            Self::Int
            | Self::Float
            | Self::String
            | Self::Nil
            | Self::Char
            | Self::Bool
            | Self::Array(_)
            | Self::CompositeInstance(_)
            | Self::CompositeDefinition(_) => true,
            _ => false,
        }
    }
}
