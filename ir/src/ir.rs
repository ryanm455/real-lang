use crate::global_builder::{IrType, fmt_named};
use std::fmt;

use symbols::interner::Symbol;

#[derive(Debug, Clone, PartialEq)]
pub enum IrExprKind {
    Copy(Box<IrExpr>),
    Sequence(Vec<IrExpr>, Box<IrExpr>),
    Temporary(Box<IrExpr>, Symbol, Vec<IrExpr>),
    Literal(syntax::ast::Literal),
    Variable(Symbol),
    BinOpAssign(Box<IrExpr>, Box<IrExpr>),
    Call(Box<IrExpr>, Vec<IrExpr>),
    Index(Box<IrExpr>, Box<IrExpr>),
    Access(Box<IrExpr>, Symbol),
    Record(Vec<(Symbol, IrExpr)>),
    Array(Vec<IrExpr>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct IrExpr {
    pub kind: IrExprKind,
    pub ty: IrType,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Ir {
    Expr(IrExpr),
    Return(Option<IrExpr>),
    Brif(IrExpr, Symbol, Symbol),
    Jump(Symbol),
    VarDecl(Symbol, bool, IrType, Option<IrExpr>),
}

fn fmt_exprs(f: &mut fmt::Formatter<'_>, exprs: &[IrExpr]) -> fmt::Result {
    for (i, expr) in exprs.iter().enumerate() {
        if i > 0 {
            f.write_str(", ")?;
        }
        write!(f, "{expr}")?;
    }
    Ok(())
}

impl fmt::Display for IrExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.kind)
    }
}

impl fmt::Display for IrExprKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IrExprKind::Temporary(value, _, _) => write!(f, "temporary({value})"),
            IrExprKind::Copy(value) => write!(f, "copy({value})"),
            IrExprKind::Sequence(effects, value) => {
                f.write_str("sequence(")?;
                for effect in effects {
                    write!(f, "{effect}; ")?;
                }
                write!(f, "{value})")
            }
            IrExprKind::Literal(literal) => write!(f, "{literal}"),
            IrExprKind::Variable(symbol) => write!(f, "{symbol}"),
            IrExprKind::BinOpAssign(lhs, rhs) => write!(f, "{lhs} = {rhs}"),
            IrExprKind::Call(callee, args) => {
                write!(f, "{callee}(")?;
                fmt_exprs(f, args)?;
                f.write_str(")")
            }
            IrExprKind::Index(lhs, rhs) => write!(f, "{lhs}[{rhs}]"),
            IrExprKind::Access(lhs, symbol) => write!(f, "{lhs}.{symbol}"),
            IrExprKind::Record(items) => {
                f.write_str("{ ")?;
                fmt_named(f, items)?;
                f.write_str(" }")
            }
            IrExprKind::Array(items) => {
                f.write_str("[")?;
                fmt_exprs(f, items)?;
                f.write_str("]")
            }
        }
    }
}

impl fmt::Display for Ir {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ir::Expr(expr) => write!(f, "{expr}"),
            Ir::Return(Some(expr)) => write!(f, "ret {expr}"),
            Ir::Return(None) => f.write_str("ret Nil"),
            Ir::Brif(cond, then_bb, else_bb) => write!(f, "brif {cond} {then_bb} {else_bb}"),
            Ir::Jump(target) => write!(f, "jump {target}"),
            Ir::VarDecl(symbol, _, ty, Some(expr)) => write!(f, "let {symbol}: {ty} = {expr};"),
            Ir::VarDecl(symbol, _, ty, None) => write!(f, "let {symbol}: {ty} = Nil;"),
        }
    }
}
