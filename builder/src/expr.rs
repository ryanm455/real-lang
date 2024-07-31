use std::fmt;

use crate::Type;

#[derive(Clone)]
pub enum Expr {
    Variable { name: String, ty: Option<Type> },
    Integer(u64),
    Double(f64),
    String(String),
    Bool(bool),
    Char(char),
    Vector(Vec<Self>),
    FnCall { name: String, args: Vec<Self> },
    Neg(Box<Self>),
    BinOp(Box<Self>, String, Box<Self>),
    Ref(Box<Self>),
    Deref(Box<Self>),
    UnOp { op: String, expr: Box<Self> },
    Raw(String),
}

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Expr::Variable { name, .. } => write!(f, "{}", name),
            Expr::Integer(n) => write!(f, "{}", n),
            Expr::Double(n) => write!(f, "{}", n),
            Expr::String(s) => write!(f, "\"{}\"", s),
            Expr::Bool(b) => write!(f, "{}", b),
            Expr::Char(c) => write!(f, "'{}'", c),
            Expr::Vector(v) => write!(
                f,
                "{{{}}}",
                v.iter()
                    .map(|e| e.to_string())
                    .collect::<Vec<String>>()
                    .join(", ")
            ),
            Expr::FnCall { name, args } => write!(
                f,
                "{}({})",
                name,
                args.iter()
                    .map(|e| e.to_string())
                    .collect::<Vec<String>>()
                    .join(", ")
            ),
            Expr::Neg(e) => write!(f, "!{}", e),
            Expr::BinOp(lhs, op, rhs) => write!(f, "{} {} {}", lhs, op, rhs),
            Expr::Ref(e) => write!(f, "&{}", e),
            Expr::Deref(e) => write!(f, "*{}", e),
            Expr::UnOp { op, expr } => write!(f, "{}{}", op, expr),
            Expr::Raw(s) => write!(f, "{}", s),
        }
    }
}
