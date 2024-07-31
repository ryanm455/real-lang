use std::fmt;

use crate::lexer;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Token {
    Fn,
    Let,
    Ret,
    If,
    Else,
    Extern,
    Variadic,
    While,
    For,
    Break,
    Continue,
    Import,
    As,
    Pub,
    Then,
    Bool(bool),
    Int(String),
    Float(String),
    Str(String),
    Char(char),
    Op(String),
    Ctrl(char),
    Ident(String),
    Type(lexer::Type),
}

pub type Span = std::ops::Range<usize>;

pub type Spanned<T> = (T, Span);

#[derive(Clone, Debug)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    EQ,
    NE,
    GT,
    LT,
    GE,
    LE,
    And,
    Or,
}

impl fmt::Display for BinOp {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            BinOp::Add => write!(f, "+"),
            BinOp::Sub => write!(f, "-"),
            BinOp::Mul => write!(f, "*"),
            BinOp::Div => write!(f, "/"),
            BinOp::EQ => write!(f, "=="),
            BinOp::NE => write!(f, "!="),
            BinOp::GT => write!(f, ">"),
            BinOp::LT => write!(f, "<"),
            BinOp::GE => write!(f, ">="),
            BinOp::LE => write!(f, "<="),
            BinOp::And => write!(f, "&&"),
            BinOp::Or => write!(f, "||"),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Type {
    Str,
    Int,
    Float,
    Bool,
    Char,
    Array(Box<Spanned<Self>>),
    Ptr(Box<Spanned<Self>>),
    Variadic(Box<Spanned<Self>>),
}

#[derive(Clone, Debug)]
pub enum Value {
    Str(String),
    Int(u64),
    Float(f64),
    Bool(bool),
    Char(char),
}

#[derive(Clone, Debug)]
pub enum Expr {
    Value(Value),
    Var(String),
    Array(Vec<Spanned<Self>>),
    Neg(Box<Spanned<Self>>),
    BinOp(Box<Spanned<Self>>, BinOp, Box<Spanned<Self>>),
    FnCall(String, Vec<Spanned<Self>>),
    Ptr(Box<Spanned<Self>>),
    Ref(Box<Spanned<Self>>),
    Idx(Box<Spanned<Self>>, Box<Spanned<Self>>),
    Dot(Spanned<String>, Box<Spanned<Self>>),
    Not(Box<Spanned<Self>>),
    Ternary {
        cond: Box<Spanned<Self>>,
        then: Box<Spanned<Self>>,
        r#else: Box<Spanned<Self>>,
    },
}

#[derive(Clone, Debug)]
pub enum Decl {
    Block(Vec<Spanned<Self>>),
    If {
        cond: Spanned<Expr>,
        body: Box<Self>,
        r#else: Box<Option<Self>>,
    },
    Else(Box<Self>),
    Return(Option<Spanned<Expr>>),
    While(Spanned<Expr>, Box<Self>),
    For {
        init: Box<Spanned<Self>>,
        cond: Spanned<Expr>,
        inc: Box<Spanned<Self>>,
        body: Box<Self>,
    },
    Break,
    Continue,
    Let(Spanned<String>, Spanned<Expr>, Option<Spanned<Type>>),
    Assign(Box<Spanned<Expr>>, Box<Spanned<Expr>>),
    Expr(Spanned<Expr>),
    Prototype {
        fn_name: String,
        args: Vec<(Spanned<String>, Spanned<Type>)>,
        ty: Option<Spanned<Type>>,
        is_extern: bool, // reference or make referable in another programs
        is_pub: bool,    // allow to import in other files
    },
    Fn {
        proto: Box<Spanned<Self>>,
        body: Box<Self>,
    },
    Import(Spanned<Vec<String>>, String),
}