use chumsky::prelude::*;

use crate::enums::{BinaryOp, Expr, Span, Spanned, Token, TopLevelExpr, Type, Value};
use crate::lexer;

fn identifier() -> impl Parser<Token, String, Error = Simple<Token>> + Clone {
    select! { Token::Ident(ident) => ident.clone() }.labelled("Identifier")
}

fn spanned_identifier() -> impl Parser<Token, Spanned<String>, Error = Simple<Token>> + Clone {
    identifier().map_with_span(|i, s: Span| (i, s))
}

fn types() -> impl Parser<Token, Spanned<Type>, Error = Simple<Token>> + Clone {
    select! {
        Token::Type(lexer::Type::Str) => Type::Str,
        Token::Type(lexer::Type::Int) => Type::Int,
        Token::Type(lexer::Type::Float) => Type::Float,
        Token::Type(lexer::Type::Bool) => Type::Bool,
        Token::Type(lexer::Type::Char) => Type::Char,
    }
    .map_with_span(|exp, span| (exp, span))
}

fn value_parser() -> impl Parser<Token, Value, Error = Simple<Token>> + Clone {
    select! {
        Token::Bool(i) => Value::Bool(i),
        Token::Int(i) => Value::Int(i.parse().unwrap()),
        Token::Float(i) => Value::Float(i.parse().unwrap()),
        Token::Str(i) => Value::Str(i),
        Token::Char(i) => Value::Char(i)
    }
    .labelled("Value")
}

fn expr_parser() -> impl Parser<Token, Spanned<Expr>, Error = Simple<Token>> + Clone {
    let expr = recursive(|expr| {
        let val = value_parser().map_with_span(|exp, span: Span| (Expr::Value(exp), span));

        let array = expr
            .clone()
            .separated_by(just(Token::Ctrl(',')))
            .delimited_by(just(Token::Ctrl('[')), just(Token::Ctrl(']')))
            .map_with_span(|items, span| (Expr::Array(items), span))
            .labelled("Array");

        let call = identifier()
            .then(
                expr.clone()
                    .separated_by(just(Token::Ctrl(',')))
                    .delimited_by(just(Token::Ctrl('(')), just(Token::Ctrl(')'))),
            )
            .map_with_span(|(n, a), span| (Expr::FnCall(n, a), span))
            .labelled("Function call");

        let var = identifier().map_with_span(|ident, span: Span| (Expr::Var(ident), span));

        let dot = spanned_identifier()
            .clone()
            .then(just(Token::Ctrl('.')).ignore_then(call.clone().or(var.clone())))
            .map_with_span(|(a, b), span| (Expr::Dot(a, Box::new(b)), span));

        let ternary = expr
            .clone()
            .delimited_by(just(Token::If), just(Token::Then))
            .then(expr.clone())
            .then_ignore(just(Token::Else))
            .then(expr.clone())
            .map_with_span(|((cond, then), r#else), span| {
                (
                    Expr::Ternary {
                        cond: Box::new(cond),
                        then: Box::new(then),
                        r#else: Box::new(r#else),
                    },
                    span,
                )
            });

        let atom = val
            .or(expr
                .clone()
                .delimited_by(just(Token::Ctrl('(')), just(Token::Ctrl(')'))))
            .or(array)
            .or(dot)
            .or(call.clone())
            .or(var.clone())
            .or(ternary);

        let idx = atom
            .clone()
            .then(
                atom.clone()
                    .delimited_by(just(Token::Ctrl('[')), just(Token::Ctrl(']')))
                    .repeated(),
            )
            .foldl(|arr, idx| {
                (
                    Expr::Idx(Box::new(arr), Box::new((idx.0, idx.1.clone()))),
                    idx.1,
                )
            });

        let ptr = just(Token::Op('*'.to_string()))
            .repeated()
            .then(idx)
            .foldr(|_, rhs| (Expr::Ptr(Box::new((rhs.0, rhs.1.clone()))), rhs.1)); // TODO
        let r#ref = just(Token::Op('&'.to_string()))
            .repeated()
            .then(ptr)
            .foldr(|_, rhs| (Expr::Ref(Box::new((rhs.0, rhs.1.clone()))), rhs.1)); // TODO

        let not = just(Token::Op('!'.to_string()))
            .repeated()
            .then(r#ref)
            .foldr(|_, rhs| (Expr::Not(Box::new((rhs.0, rhs.1.clone()))), rhs.1)); // TODO

        let unary = just(Token::Op('-'.to_string()))
            .repeated()
            .then(not)
            .foldr(|_, rhs| (Expr::Neg(Box::new((rhs.0, rhs.1.clone()))), rhs.1)); // TODO

        let op = just(Token::Op('/'.to_string()))
            .to(BinaryOp::Div)
            .or(just(Token::Op('*'.to_string())).to(BinaryOp::Mul));

        let product = unary
            .clone()
            .then(op.then(unary).repeated())
            .foldl(|lhs, (op, rhs)| {
                let span = lhs.1.start..rhs.1.end;
                (Expr::BinaryOp(Box::new(lhs), op, Box::new(rhs)), span)
            });

        let op = just(Token::Op('+'.to_string()))
            .to(BinaryOp::Add)
            .or(just(Token::Op('-'.to_string())).to(BinaryOp::Sub));

        let sum = product
            .clone()
            .then(op.then(product).repeated())
            .foldl(|lhs, (op, rhs)| {
                let span = lhs.1.start..rhs.1.end;
                (Expr::BinaryOp(Box::new(lhs), op, Box::new(rhs)), span)
            });

        let op = just(Token::Op("==".to_string()))
            .to(BinaryOp::EQ)
            .or(just(Token::Op("!=".to_string()))
                .to(BinaryOp::NE)
                .or(just(Token::Op(">".to_string()))
                    .to(BinaryOp::GT)
                    .or(just(Token::Op("<".to_string())).to(BinaryOp::LT))
                    .or(just(Token::Op(">=".to_string()))
                        .to(BinaryOp::GE)
                        .or(just(Token::Op("<=".to_string())).to(BinaryOp::LE)))));

        let comp = sum
            .clone()
            .then(op.then(sum).repeated())
            .foldl(|lhs, (op, rhs)| {
                let span = lhs.1.start..rhs.1.end;
                (Expr::BinaryOp(Box::new(lhs), op, Box::new(rhs)), span)
            });

        let op = just(Token::Op('&'.to_string()))
            .then(just(Token::Op('&'.to_string())))
            .to(BinaryOp::And)
            .or(just(Token::Op("||".to_owned())).to(BinaryOp::Or));

        let and_or = comp
            .clone()
            .then(op.then(comp).repeated())
            .foldl(|lhs, (op, rhs)| {
                let span = lhs.1.start..rhs.1.end;
                (Expr::BinaryOp(Box::new(lhs), op, Box::new(rhs)), span)
            });

        and_or
    });

    recursive(|decl| {
        let block = decl
            .repeated()
            .delimited_by(just(Token::Ctrl('{')), just(Token::Ctrl('}')))
            .map_with_span(|body, span| (Expr::Block(body), span));

        let r#let = just(Token::Let)
            .ignore_then(
                spanned_identifier().then(
                    just(Token::Ctrl(':'))
                        .ignore_then(type_parser(expr.clone()))
                        .or_not(),
                ),
            )
            .then_ignore(just(Token::Op('='.to_string())))
            .then(expr.clone())
            .then_ignore(just(Token::Ctrl(';')))
            .map_with_span(|((name, r#type), rhs), span| {
                (Expr::Let(name, Box::new(rhs), r#type), span)
            })
            .labelled("Let");

        let r#return = just(Token::Ret)
            .ignore_then(expr.clone().or_not())
            .then_ignore(just(Token::Ctrl(';')))
            .map_with_span(|expr, span| (Expr::Return(Box::new(expr)), span))
            .labelled("Return");

        let r#if = recursive(|r#if| {
            just(Token::If)
                .ignore_then(expr.clone())
                .then(block.clone())
                .then(
                    just(Token::Else)
                        .ignore_then(r#if.or(block.clone()))
                        .or_not(),
                )
                .map_with_span(|((cond, body), r#else), span| {
                    (
                        Expr::If {
                            cond: Box::new(cond),
                            body: Box::new(body),
                            r#else: r#else.and_then(|b| {
                                Some(Box::new((Expr::Else(Box::new((b.0, b.1.clone()))), b.1)))
                            }),
                        },
                        span,
                    )
                })
        })
        .labelled("If statement");

        let r#while = just(Token::While)
            .ignore_then(expr.clone())
            .then(block.clone())
            .map_with_span(|(cond, body), span| {
                (Expr::While(Box::new(cond), Box::new(body)), span)
            });

        let assign_without_semi = expr
            .clone()
            .then_ignore(just(Token::Op('='.to_string())))
            .then(expr.clone())
            .map_with_span(|(var, val), span| (Expr::Assign(Box::new(var), Box::new(val)), span));

        let r#for = just(Token::For)
            .ignore_then(r#let.clone())
            .then(expr.clone())
            .then_ignore(just(Token::Ctrl(';')))
            .then(assign_without_semi.clone())
            .then(block)
            .map_with_span(|(((init, cond), inc), body), span| {
                (
                    Expr::For {
                        init: Box::new(init),
                        cond: Box::new(cond),
                        inc: Box::new(inc),
                        body: Box::new(body),
                    },
                    span,
                )
            });

        let r#break = just(Token::Break)
            .then_ignore(just(Token::Ctrl(';')))
            .map_with_span(|_, span| (Expr::Break, span));
        let r#continue = just(Token::Continue)
            .then_ignore(just(Token::Ctrl(';')))
            .map_with_span(|_, span| (Expr::Continue, span));

        let assign = assign_without_semi.then_ignore(just(Token::Ctrl(';')));

        r#return
            .or(r#let)
            .or(r#if)
            .or(r#while)
            .or(r#for)
            .or(r#break)
            .or(r#continue)
            .or(assign)
            .or(expr.then_ignore(just(Token::Ctrl(';'))))
    })
}

fn type_parser(
    expr_parse: impl Parser<Token, Spanned<Expr>, Error = Simple<Token>> + Clone + 'static,
) -> impl Parser<Token, Spanned<Type>, Error = Simple<Token>> + Clone {
    recursive(|r#type| {
        just(Token::Op('*'.to_string()))
            .ignore_then(r#type.clone())
            .map_with_span(|rhs, span: Span| (Type::Ptr(Box::new(rhs)), span))
            .or(expr_parse
                .or_not()
                .delimited_by(just(Token::Ctrl('[')), just(Token::Ctrl(']')))
                .then(r#type.clone())
                .map_with_span(|(size, rhs), span: Span| {
                    (Type::Array(Box::new(rhs), Box::new(size)), span)
                }))
            .or(types())
    })
}

fn fn_type_parser() -> impl Parser<Token, Spanned<Type>, Error = Simple<Token>> + Clone {
    recursive(|r#type| {
        just(Token::Op('*'.to_string()))
            .ignore_then(r#type.clone())
            .map_with_span(|rhs, span: Span| (Type::Ptr(Box::new(rhs)), span))
            .or(just(Token::Ctrl('['))
                .ignore_then(just(Token::Ctrl(']')))
                .then(r#type.clone())
                .map_with_span(|(_, rhs), span: Span| {
                    (Type::Array(Box::new(rhs), Box::new(None)), span)
                }))
            .or(types())
    })
}

pub fn parser() -> impl Parser<Token, Vec<Spanned<TopLevelExpr>>, Error = Simple<Token>> + Clone {
    let type_def_fn = just(Token::Ctrl(':'))
        .ignore_then(just(Token::Variadic).or_not().map(|t| t.is_some()))
        .then(fn_type_parser())
        .map_with_span(|(variadic, exp), span| {
            if variadic {
                (Type::Variadic(Box::new(exp)), span)
            } else {
                exp
            }
        });

    let r#fn = one_of::<_, _, Simple<Token>>(vec![Token::Extern, Token::Pub])
        .repeated()
        .then_ignore(just(Token::Fn))
        .map(|t| (t.contains(&Token::Extern), t.contains(&Token::Pub)));

    let prototype = r#fn
        .then(identifier())
        .then(
            spanned_identifier()
                .then(type_def_fn)
                .separated_by(just(Token::Ctrl(',')))
                .delimited_by(just(Token::Ctrl('(')), just(Token::Ctrl(')'))),
        )
        .then(
            just(Token::Ctrl(':'))
                .ignore_then(fn_type_parser())
                .or_not(),
        )
        .map_with_span(|((((is_extern, is_pub), fn_name), args), ty), span| {
            (
                TopLevelExpr::Prototype {
                    fn_name,
                    args,
                    ty,
                    is_extern,
                    is_pub,
                },
                span,
            )
        });

    let r#fn = prototype
        .clone()
        .then(
            expr_parser()
                .repeated()
                .delimited_by(just(Token::Ctrl('{')), just(Token::Ctrl('}')))
                .map_with_span(|body, span| (Expr::Block(body), span)),
        )
        .map_with_span(|(proto, body), span| {
            (
                TopLevelExpr::Fn {
                    proto: Box::new(proto),
                    body,
                },
                span,
            )
        })
        .labelled("Function");

    let import = just(Token::Import)
        .ignore_then(
            select! {
                Token::Str(i) => i
            }
            .map_with_span(|s, sp| (s, sp)),
        )
        .then(just(Token::As).ignore_then(identifier()).or_not())
        .then_ignore(just(Token::Ctrl(';')))
        .map_with_span(|(file, r#as), span| (TopLevelExpr::Import(file, r#as), span));

    let r#let = just(Token::Pub)
        .or_not()
        .map(|p| p.is_some())
        .then_ignore(just(Token::Let))
        .then(
            identifier().then(
                just(Token::Ctrl(':'))
                    .ignore_then(fn_type_parser().map(|t| t.0))
                    .or_not(),
            ),
        )
        .then_ignore(just(Token::Op('='.to_string())))
        .then(value_parser())
        .then_ignore(just(Token::Ctrl(';')))
        .map_with_span(|((is_pub, (name, r#type)), rhs), span| {
            (TopLevelExpr::Let(name, rhs, r#type, is_pub), span)
        })
        .labelled("Let");

    r#fn.or(prototype.then_ignore(just(Token::Ctrl(';'))))
        .or(import)
        .or(r#let)
        .repeated()
        .then_ignore(end())
}
