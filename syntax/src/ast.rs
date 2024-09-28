use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use symbols::interner::Symbol;

use crate::ty::Type;

#[derive(Clone, Debug)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Gt,
    Lt,
    Ge,
    Le,
    And,
    Or,
    Assign,
    AddAssign,
    SubAssign,
    MulAssign,
    DivAssign,
}

#[derive(Clone, Debug)]
pub enum UnaryOp {
    Neg,
    Not,
    Pos,
}

#[derive(Clone, Debug)]
pub struct UnaryOpExpr {
    pub op: UnaryOp,
    pub rhs: Box<Expr>,
}

#[derive(Clone, Debug)]
pub struct BinOpExpr {
    pub lhs: Box<Expr>,
    pub op: BinOp,
    pub rhs: Box<Expr>,
}

impl fmt::Display for BinOp {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            BinOp::Add => write!(f, "+"),
            BinOp::Sub => write!(f, "-"),
            BinOp::Mul => write!(f, "*"),
            BinOp::Div => write!(f, "/"),
            BinOp::Mod => write!(f, "%"),
            BinOp::Eq => write!(f, "=="),
            BinOp::Ne => write!(f, "!="),
            BinOp::Gt => write!(f, ">"),
            BinOp::Lt => write!(f, "<"),
            BinOp::Ge => write!(f, ">="),
            BinOp::Le => write!(f, "<="),
            BinOp::And => write!(f, "&&"),
            BinOp::Or => write!(f, "||"),
            BinOp::Assign => write!(f, "=="),
            BinOp::AddAssign => todo!(),
            BinOp::SubAssign => todo!(),
            BinOp::MulAssign => todo!(),
            BinOp::DivAssign => todo!(),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Literal {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Char(char),
    Nil,
}

impl Literal {
    pub fn literal_type(&self) -> Type {
        match self {
            Literal::Str(_) => Type::String,
            Literal::Int(_) => Type::Int,
            Literal::Float(_) => Type::Float,
            Literal::Bool(_) => Type::Bool,
            Literal::Char(_) => Type::Char,
            Literal::Nil => Type::Nil,
        }
    }
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Literal(Literal),
    Variable(Symbol),
    Array(Vec<Expr>),
    UnaryOp(UnaryOpExpr),
    BinOp(BinOpExpr),
    Call(Box<Expr>, Vec<Expr>),
    Index(Box<Expr>, Box<Expr>),
    Access(Box<Expr>, Symbol),
    StructInstantiation(Symbol, Vec<(Symbol, Expr)>),
    Ternary {
        cond: Box<Expr>,
        then: Box<Expr>,
        r#else: Box<Expr>,
    },
    Record(Vec<(Symbol, Expr)>),
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub ty: Type,
}

#[derive(Clone, Debug)]
pub struct Prototype {
    pub name: Symbol,
    pub args: Vec<TypedIdentifier>,
    pub ty: Type,
    pub is_pub: bool,
    pub is_extern: bool,
}

pub type TypedIdentifier = (Symbol, Type);

#[derive(Clone, Debug)]
pub struct Function {
    pub prototype: Prototype,
    pub body: Vec<Stmt>,
}


#[derive(Clone, Debug)]
pub enum Stmt {
    If {
        cond: Expr,
        body: Vec<Self>,
        r#else: Option<Box<Self>>,
    },
    Else(Vec<Self>),
    Return(Option<Expr>),
    While(Expr, Vec<Self>),
    For {
        init: Box<Self>,
        cond: Expr,
        inc: Expr,
        body: Vec<Self>,
    },
    Break,
    Continue,
    VarDecl(Symbol, bool, Type, Option<Expr>),
    Expr(Expr),
    Fn(Rc<RefCell<Function>>),
    Prototype(Rc<RefCell<Prototype>>),
    Struct(Rc<RefCell<CompositeType>>),
    Type(TypedIdentifier),

    ExternBlock(Vec<Self>),

    GlobalDecl(GlobalDecl), // internal
}

pub type GlobalDecl = (Symbol, Type);

#[derive(Clone, Debug)]
pub struct CompositeType {
    pub name: Symbol,
    pub body: Vec<Stmt>,
}