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
pub enum BinaryOp {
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

#[derive(Clone, Debug)]
pub enum Type {
    Str,
    Int,
    Float,
    Bool,
    Char,
    Array(Box<Spanned<Self>>, Box<Option<Spanned<Expr>>>),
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
    Let(Spanned<String>, Box<Spanned<Self>>, Option<Spanned<Type>>),
    Neg(Box<Spanned<Self>>),
    BinaryOp(Box<Spanned<Self>>, BinaryOp, Box<Spanned<Self>>),
    FnCall(String, Vec<Spanned<Self>>),
    Block(Vec<Spanned<Self>>),
    If {
        cond: Box<Spanned<Self>>,
        body: Box<Spanned<Self>>,
        r#else: Option<Box<Spanned<Self>>>,
    },
    Else(Box<Spanned<Self>>),
    Return(Box<Option<Spanned<Self>>>),
    Ptr(Box<Spanned<Self>>),
    Ref(Box<Spanned<Self>>),
    Idx(Box<Spanned<Self>>, Box<Spanned<Self>>),
    While(Box<Spanned<Self>>, Box<Spanned<Self>>),
    For {
        init: Box<Spanned<Self>>,
        cond: Box<Spanned<Self>>,
        inc: Box<Spanned<Self>>,
        body: Box<Spanned<Self>>,
    },
    Break,
    Continue,
    Assign(Box<Spanned<Self>>, Box<Spanned<Self>>),
    Dot(Spanned<String>, Box<Spanned<Self>>),
    Not(Box<Spanned<Self>>),
    Ternary {
        cond: Box<Spanned<Self>>,
        then: Box<Spanned<Self>>,
        r#else: Box<Spanned<Self>>,
    },
}

#[derive(Clone)]
pub enum TopLevelExpr {
    Let(String, Value, Option<Type>, bool),
    Prototype {
        fn_name: String,
        args: Vec<(Spanned<String>, Spanned<Type>)>,
        ty: Option<Spanned<Type>>,
        is_extern: bool, // reference or make referable in another file
        is_pub: bool,    // allow to import in other files
    },
    Fn {
        proto: Box<Spanned<TopLevelExpr>>,
        body: Spanned<Expr>,
    },
    Import(Spanned<String>, Option<String>),
}