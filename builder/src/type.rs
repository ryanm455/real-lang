use core::fmt;

#[derive(Clone)]
pub enum Type {
    Bool,
    Int,
    Double,
    String,
    Char,
    Void,
    Vector(Box<Type>),
    Ptr(Box<Type>),
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Type::Bool => write!(f, "bool"),
            Type::Int => write!(f, "int"),
            Type::Double => write!(f, "double"),
            Type::String => write!(f, "std::string"),
            Type::Char => write!(f, "char"),
            Type::Void => write!(f, "void"),
            Type::Vector(ty) => write!(f, "std::vector<{}>", ty),
            Type::Ptr(ty) => write!(f, "*{}", ty),
        }
    }
}