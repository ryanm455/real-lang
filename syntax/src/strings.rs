use crate::ast::{BinOp, BinOpExpr, CallExpr, Expr, ExprKind, Literal};
use crate::ty::{StandardLibraryType, Type, TypeKind};
use crate::type_provider::TypeStorage;
use errors::SimpleSpan;
use symbols::interner::Symbol;

pub fn literal(text: String, span: SimpleSpan, store: &mut TypeStorage) -> Expr {
    Expr {
        kind: ExprKind::Literal(Literal::Str(text)),
        ty: Type::new(
            store.add(TypeKind::StandardLibrary(StandardLibraryType::String)),
            span,
        ),
        span,
    }
}

fn concat(left: Expr, right: Expr, store: &mut TypeStorage) -> Expr {
    let span = SimpleSpan {
        end: right.span.end,
        ..left.span
    };
    Expr {
        kind: ExprKind::BinOp(BinOpExpr {
            lhs: Box::new(left),
            op: BinOp::Add,
            rhs: Box::new(right),
        }),
        ty: Type::new(store.add(TypeKind::Unknown), span),
        span,
    }
}

pub fn append(
    prefix: Expr,
    value: Expr,
    text: String,
    tail: SimpleSpan,
    store: &mut TypeStorage,
) -> Expr {
    let span = value.span;
    let callee = Expr {
        kind: ExprKind::Variable(Symbol::intern("stringify")),
        ty: Type::new(store.add(TypeKind::Unknown), span),
        span,
    };
    let formatted = Expr {
        kind: ExprKind::Call(CallExpr {
            callee: Box::new(callee),
            args: vec![value],
            generic_args: None,
        }),
        ty: Type::new(store.add(TypeKind::Unknown), span),
        span,
    };
    let result = if matches!(&prefix.kind, ExprKind::Literal(Literal::Str(s)) if s.is_empty()) {
        formatted
    } else {
        concat(prefix, formatted, store)
    };
    if text.is_empty() {
        return result;
    }
    concat(result, literal(text, tail, store), store)
}
