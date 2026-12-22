use crate::global_builder::IrType;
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
                write!(f, "sequence(")?;
                for effect in effects {
                    write!(f, "{effect}; ")?;
                }
                write!(f, "{value})")
            }
            IrExprKind::Literal(literal) => write!(f, "{}", literal),
            IrExprKind::Variable(symbol) => write!(f, "{}", symbol),
            IrExprKind::BinOpAssign(ir_expr, ir_expr1) => write!(f, "{} = {}", ir_expr, ir_expr1),
            IrExprKind::Call(ir_expr, ir_exprs) => {
                let args = ir_exprs
                    .iter()
                    .map(|s| format!("{}", s))
                    .collect::<Vec<_>>()
                    .join(", ");
                write!(f, "{}({})", ir_expr, args)
            }
            IrExprKind::Index(ir_expr, ir_expr1) => write!(f, "{}[{}]", ir_expr, ir_expr1),
            IrExprKind::Access(ir_expr, symbol) => {
                write!(f, "{}.{}", ir_expr, symbol)
            }
            IrExprKind::Record(items) => write!(
                f,
                "{{ {} }}",
                items
                    .iter()
                    .map(|s| format!("{}: {}", s.0, s.1))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            IrExprKind::Array(items) => write!(
                f,
                "[{}]",
                items
                    .iter()
                    .map(|e| format!("{}", e))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
}

impl fmt::Display for Ir {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ir::Expr(ir_expr) => write!(f, "{}", ir_expr),
            Ir::Return(ir_expr) => write!(
                f,
                "ret {}",
                ir_expr
                    .as_ref()
                    .map_or("Nil".to_string(), |e| format!("{}", e))
            ),
            Ir::Brif(ir_expr, symbol, symbol1) => {
                write!(f, "brif {} {} {}", ir_expr, symbol, symbol1)
            }
            Ir::Jump(symbol) => write!(f, "jump {}", symbol),
            Ir::VarDecl(symbol, _, ir_type, ir_expr) => write!(
                f,
                "let {}: {} = {};",
                symbol,
                ir_type,
                ir_expr
                    .as_ref()
                    .map_or("Nil".to_string(), |e| format!("{}", e))
            ),
        }
    }
}
