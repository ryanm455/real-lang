// use crate::{lexer::Token, Span, Spanned};
// use chumsky::prelude::*;
// use std::fmt;

// // Type aliases for common parser types
// type TokenParser<T> = BoxedParser<'static, Token, T, Simple<Token>>;
// type SpannedParser<T> = BoxedParser<'static, Token, Spanned<T>, Simple<Token>>;

// #[derive(Clone, Debug)]
// pub enum BinOp {
//     Add,
//     Sub,
//     Mul,
//     Div,
//     EQ,
//     NE,
//     GT,
//     LT,
//     GE,
//     LE,
//     And,
//     Or,
// }

// #[derive(Clone, Debug)]
// pub enum UnaryOp {
//     Neg,
//     Not,
//     Pos,
// }

// impl fmt::Display for BinOp {
//     fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
//         match self {
//             BinOp::Add => write!(f, "+"),
//             BinOp::Sub => write!(f, "-"),
//             BinOp::Mul => write!(f, "*"),
//             BinOp::Div => write!(f, "/"),
//             BinOp::EQ => write!(f, "=="),
//             BinOp::NE => write!(f, "!="),
//             BinOp::GT => write!(f, ">"),
//             BinOp::LT => write!(f, "<"),
//             BinOp::GE => write!(f, ">="),
//             BinOp::LE => write!(f, "<="),
//             BinOp::And => write!(f, "&&"),
//             BinOp::Or => write!(f, "||"),
//         }
//     }
// }

// #[derive(Clone, Debug, PartialEq)]
// pub struct AstType {
//     pub name: String,
//     pub generic_params: Vec<Spanned<AstType>>,
// }

// #[derive(Clone, Debug)]
// pub enum AstValue {
//     Str(String),
//     Int(i64),
//     Float(f64),
//     Bool(bool),
//     Char(char),
// }

// #[derive(Clone, Debug)]
// pub enum AstExpr {
//     Value(AstValue),
//     Var(String),
//     Array(Vec<Spanned<Self>>),
//     UnaryOp(UnaryOp, Box<Spanned<Self>>),
//     BinOp(Box<Spanned<Self>>, BinOp, Box<Spanned<Self>>),
//     FnCall(String, Vec<Spanned<AstType>>, Vec<Spanned<Self>>),
//     Index(Box<Spanned<Self>>, Box<Spanned<Self>>),
//     Access(Box<Spanned<Self>>, Box<Spanned<Self>>),
//     StructInstantiation(
//         Spanned<String>,
//         Vec<Spanned<AstType>>,
//         Vec<(Spanned<String>, Spanned<AstExpr>)>,
//     ),
//     Ternary {
//         cond: Box<Spanned<Self>>,
//         then: Box<Spanned<Self>>,
//         r#else: Box<Spanned<Self>>,
//     },
// }

// #[derive(Clone, Debug, PartialEq)]
// pub struct AstPrototype {
//     pub name: String,
//     pub params: Vec<AstTypedIdentifier>,
//     pub ty: Option<Spanned<AstType>>,
//     pub is_extern: bool,
//     pub is_pub: bool,
//     pub generic_params: Vec<Spanned<String>>,
// }

// #[derive(Clone, Debug, PartialEq)]
// pub struct AstTypedIdentifier {
//     pub name: Spanned<String>,
//     pub ty: Spanned<AstType>,
// }

// #[derive(Clone, Debug)]
// pub struct AstFunction {
//     pub prototype: Spanned<AstPrototype>,
//     pub body: Vec<Spanned<AstDecl>>,
// }

// #[derive(Clone, Debug)]
// pub enum AstStructBody {
//     Type(AstTypedIdentifier),
//     Let(AstTypedIdentifier),
//     Fn(Spanned<AstFunction>),
// }

// #[derive(Clone, Debug)]
// pub enum AstProtocolBody {
//     Type(AstTypedIdentifier),
//     Let(AstTypedIdentifier),
//     Proto(Spanned<AstPrototype>),
// }

// #[derive(Clone, Debug)]
// pub struct AstStruct {
//     pub name: String,
//     pub type_aliases: Vec<AstTypedIdentifier>,
//     pub methods: Vec<Spanned<AstFunction>>,
//     pub fields: Vec<AstTypedIdentifier>,
//     pub generic_params: Vec<Spanned<String>>,
//     pub protocols: Vec<Spanned<AstType>>,
// }

// #[derive(Clone, Debug)]
// pub enum AstDecl {
//     Block(Vec<Spanned<Self>>),
//     If {
//         cond: Spanned<AstExpr>,
//         body: Box<Self>,
//         r#else: Box<Option<Self>>,
//     },
//     Else(Box<Self>),
//     Return(Option<Spanned<AstExpr>>),
//     While(Spanned<AstExpr>, Box<Self>),
//     For {
//         init: Box<Spanned<Self>>,
//         cond: Spanned<AstExpr>,
//         inc: Box<Spanned<Self>>,
//         body: Box<Self>,
//     },
//     Break,
//     Continue,
//     Let(Spanned<String>, Spanned<AstExpr>, Option<Spanned<AstType>>),
//     Assign(Spanned<AstExpr>, Spanned<AstExpr>),
//     Expr(Spanned<AstExpr>),
//     Prototype(Spanned<AstPrototype>),
//     Fn(Spanned<AstFunction>),
//     Import(Spanned<Vec<String>>, String),
//     Struct(Spanned<AstStruct>),
//     Protocol {
//         name: String,
//         type_aliases: Vec<AstTypedIdentifier>,
//         prototypes: Vec<Spanned<AstPrototype>>,
//         fields: Vec<AstTypedIdentifier>,
//     },
//     Type(AstTypedIdentifier),
// }

// // Reusable parser components
// fn identifier() -> TokenParser<String> {
//     select! { Token::Ident(ident) => ident.clone() }
//         .labelled("Identifier")
//         .boxed()
// }

// fn spanned_identifier() -> SpannedParser<String> {
//     identifier().map_with_span(|i, s: Span| (i, s)).boxed()
// }

// fn value_parser() -> TokenParser<AstValue> {
//     select! {
//         Token::Bool(i) => AstValue::Bool(i),
//         Token::Int(i) => AstValue::Int(i.parse().unwrap()),
//         Token::Float(i) => AstValue::Float(i.parse().unwrap()),
//         Token::Str(i) => AstValue::Str(i),
//         Token::Char(i) => AstValue::Char(i)
//     }
//     .labelled("AstValue")
//     .boxed()
// }

// fn delimited<T, U, V>(
//     left: impl Parser<Token, T, Error = Simple<Token>> + Clone,
//     parser: impl Parser<Token, U, Error = Simple<Token>> + Clone,
//     right: impl Parser<Token, V, Error = Simple<Token>> + Clone,
// ) -> impl Parser<Token, U, Error = Simple<Token>> + Clone {
//     left.ignore_then(parser).then_ignore(right)
// }

// fn binary_op(
//     atom: impl Parser<Token, Spanned<AstExpr>, Error = Simple<Token>> + Clone,
//     op_parser: impl Parser<Token, BinOp, Error = Simple<Token>> + Clone,
// ) -> impl Parser<Token, Spanned<AstExpr>, Error = Simple<Token>> + Clone {
//     atom.clone()
//         .then(op_parser.then(atom).repeated())
//         .foldl(|lhs, (op, rhs)| {
//             let span = lhs.1.start..rhs.1.end;
//             (AstExpr::BinOp(Box::new(lhs), op, Box::new(rhs)), span)
//         })
// }

// fn expr_parser() -> SpannedParser<AstExpr> {
//     recursive(|expr| {
//         let val = value_parser().map_with_span(|exp, span: Span| (AstExpr::Value(exp), span));

//         let array = expr
//             .clone()
//             .separated_by(just(Token::Ctrl(',')))
//             .delimited_by(just(Token::Ctrl('[')), just(Token::Ctrl(']')))
//             .map_with_span(|items, span| (AstExpr::Array(items), span))
//             .labelled("Array");

//         let call = identifier()
//             .then(expr_type_param_parser().or_not())
//             .then(delimited(
//                 just(Token::Ctrl('(')),
//                 expr.clone().separated_by(just(Token::Ctrl(','))),
//                 just(Token::Ctrl(')')),
//             ))
//             .map_with_span(|((n, t), a), span| (AstExpr::FnCall(n, t.unwrap_or_default(), a), span))
//             .labelled("Function call");

//         let struct_declare = spanned_identifier()
//             .then(
//                 spanned_identifier()
//                     .then_ignore(just(Token::Ctrl(':')))
//                     .then(expr.clone())
//                     .separated_by(just(Token::Ctrl(',')))
//                     .delimited_by(just(Token::Ctrl('{')), just(Token::Ctrl('}'))),
//             )
//             .then(expr_type_param_parser().or_not())
//             .map_with_span(|((name, fields), generic_params), span| {
//                 (
//                     AstExpr::StructInstantiation(name, generic_params.unwrap_or_default(), fields),
//                     span,
//                 )
//             });

//         let var = identifier().map_with_span(|ident, span: Span| (AstExpr::Var(ident), span));

//         let ternary = expr
//             .clone()
//             .delimited_by(just(Token::If), just(Token::Then))
//             .then(expr.clone())
//             .then_ignore(just(Token::Else))
//             .then(expr.clone())
//             .map_with_span(|((cond, then), r#else), span| {
//                 (
//                     AstExpr::Ternary {
//                         cond: Box::new(cond),
//                         then: Box::new(then),
//                         r#else: Box::new(r#else),
//                     },
//                     span,
//                 )
//             });

//         let atom = choice((
//             val,
//             expr.clone()
//                 .delimited_by(just(Token::Ctrl('(')), just(Token::Ctrl(')'))),
//             array,
//             call.clone(),
//             struct_declare,
//             var.clone(),
//             ternary,
//         ));

//         let idx = atom
//             .clone()
//             .then(
//                 atom.clone()
//                     .delimited_by(just(Token::Ctrl('[')), just(Token::Ctrl(']')))
//                     .repeated(),
//             )
//             .foldl(|arr, idx| {
//                 (
//                     AstExpr::Index(Box::new(arr), Box::new((idx.0, idx.1.clone()))),
//                     idx.1,
//                 )
//             });

//         let access = idx
//             .clone()
//             .then(just(Token::Ctrl('.')).ignore_then(call.or(var)).repeated())
//             .foldl(|a, b| (AstExpr::Access(Box::new(a), Box::new(b.clone())), b.1));

//         let not = just(Token::Op('!'.to_string()))
//             .repeated()
//             .then(access)
//             .foldr(|_, rhs| {
//                 (
//                     AstExpr::UnaryOp(UnaryOp::Not, Box::new((rhs.0, rhs.1.clone()))),
//                     rhs.1,
//                 )
//             });

//         let pos = just(Token::Op('+'.to_string()))
//             .repeated()
//             .then(not)
//             .foldr(|_, rhs| {
//                 (
//                     AstExpr::UnaryOp(UnaryOp::Pos, Box::new((rhs.0, rhs.1.clone()))),
//                     rhs.1,
//                 )
//             });

//         let unary = just(Token::Op('-'.to_string()))
//             .repeated()
//             .then(pos)
//             .foldr(|_, rhs| {
//                 (
//                     AstExpr::UnaryOp(UnaryOp::Neg, Box::new((rhs.0, rhs.1.clone()))),
//                     rhs.1,
//                 )
//             });

//         let product = binary_op(
//             unary.clone(),
//             just(Token::Op('/'.to_string()))
//                 .to(BinOp::Div)
//                 .or(just(Token::Op('*'.to_string())).to(BinOp::Mul)),
//         );

//         let sum = binary_op(
//             product.clone(),
//             just(Token::Op('+'.to_string()))
//                 .to(BinOp::Add)
//                 .or(just(Token::Op('-'.to_string())).to(BinOp::Sub)),
//         );

//         let comp = binary_op(
//             sum.clone(),
//             choice((
//                 just(Token::Op("==".to_string())).to(BinOp::EQ),
//                 just(Token::Op("!=".to_string())).to(BinOp::NE),
//                 just(Token::Op(">".to_string())).to(BinOp::GT),
//                 just(Token::Op("<".to_string())).to(BinOp::LT),
//                 just(Token::Op(">=".to_string())).to(BinOp::GE),
//                 just(Token::Op("<=".to_string())).to(BinOp::LE),
//             )),
//         );

//         let and_or = binary_op(
//             comp.clone(),
//             just(Token::Op('&'.to_string()))
//                 .then(just(Token::Op('&'.to_string())))
//                 .to(BinOp::And)
//                 .or(just(Token::Op("||".to_owned())).to(BinOp::Or)),
//         );

//         and_or
//     })
//     .boxed()
// }

// fn type_parser() -> SpannedParser<AstType> {
//     recursive(|r#type| {
//         identifier()
//             .then(
//                 delimited(
//                     just(Token::Op("<".to_string())),
//                     r#type.clone().separated_by(just(Token::Ctrl(','))),
//                     just(Token::Op(">".to_string())),
//                 )
//                 .or_not(),
//             )
//             .map_with_span(|(name, params), span| {
//                 (
//                     AstType {
//                         name,
//                         generic_params: params.unwrap_or_default(),
//                     },
//                     span,
//                 )
//             })
//     })
//     .boxed()
// }

// fn decl_parser() -> SpannedParser<AstDecl> {
//     let expr = expr_parser();

//     recursive(|decl| {
//         let block = decl
//             .repeated()
//             .delimited_by(just(Token::Ctrl('{')), just(Token::Ctrl('}')))
//             .map(|b| AstDecl::Block(b));

//         let r#let = just(Token::Let)
//             .ignore_then(
//                 spanned_identifier()
//                     .then(just(Token::Ctrl(':')).ignore_then(type_parser()).or_not()),
//             )
//             .then_ignore(just(Token::Op('='.to_string())))
//             .then(expr.clone())
//             .then_ignore(just(Token::Ctrl(';')))
//             .map_with_span(|((name, r#type), rhs), span| (AstDecl::Let(name, rhs, r#type), span))
//             .labelled("Let");

//         let r#return = just(Token::Ret)
//             .ignore_then(expr.clone().or_not())
//             .then_ignore(just(Token::Ctrl(';')))
//             .map_with_span(|e, s| (AstDecl::Return(e), s))
//             .labelled("Return");

//         let r#if = recursive(|r#if| {
//             just(Token::If)
//                 .ignore_then(expr.clone())
//                 .then(block.clone())
//                 .then(
//                     just(Token::Else)
//                         .ignore_then(
//                             r#if.map(|(b, _)| (b))
//                                 .or(block.clone())
//                                 .map(|e| AstDecl::Else(Box::new(e))),
//                         )
//                         .or_not(),
//                 )
//                 .map_with_span(|((cond, body), r#else), span| {
//                     (
//                         AstDecl::If {
//                             cond,
//                             body: Box::new(body),
//                             r#else: Box::new(r#else),
//                         },
//                         span,
//                     )
//                 })
//         })
//         .labelled("If statement");

//         let r#while = just(Token::While)
//             .ignore_then(expr.clone())
//             .then(block.clone())
//             .map_with_span(|(cond, body), span| (AstDecl::While(cond, Box::new(body)), span));

//         let assign_without_semi = expr
//             .clone()
//             .then_ignore(just(Token::Op('='.to_string())))
//             .then(expr.clone())
//             .map_with_span(|(var, val), span| (AstDecl::Assign(var, val), span));

//         let r#for = just(Token::For)
//             .ignore_then(r#let.clone())
//             .then(expr.clone())
//             .then_ignore(just(Token::Ctrl(';')))
//             .then(assign_without_semi.clone())
//             .then(block)
//             .map_with_span(|(((init, cond), inc), body), span| {
//                 (
//                     AstDecl::For {
//                         init: Box::new(init),
//                         cond,
//                         inc: Box::new(inc),
//                         body: Box::new(body),
//                     },
//                     span,
//                 )
//             });

//         let r#break = just(Token::Break)
//             .then_ignore(just(Token::Ctrl(';')))
//             .map_with_span(|_, span| (AstDecl::Break, span));
//         let r#continue = just(Token::Continue)
//             .then_ignore(just(Token::Ctrl(';')))
//             .map_with_span(|_, span| (AstDecl::Continue, span));

//         let assign = assign_without_semi.then_ignore(just(Token::Ctrl(';')));

//         r#return
//             .or(r#let)
//             .or(r#if)
//             .or(r#while)
//             .or(r#for)
//             .or(r#break)
//             .or(r#continue)
//             .or(assign)
//             .or(expr
//                 .then_ignore(just(Token::Ctrl(';')))
//                 .map_with_span(|e, s| (AstDecl::Expr(e), s)))
//     })
//     .boxed()
// }

// fn expr_type_param_parser() -> TokenParser<Vec<Spanned<AstType>>> {
//     type_parser()
//         .repeated()
//         .delimited_by(
//             just(Token::Op("<".to_string())),
//             just(Token::Op(">".to_string())),
//         )
//         .boxed()
// }

// fn type_parameter_parser() -> TokenParser<Vec<Spanned<String>>> {
//     spanned_identifier()
//         .repeated()
//         .delimited_by(
//             just(Token::Op("<".to_string())),
//             just(Token::Op(">".to_string())),
//         )
//         .boxed()
// }

// pub fn parser() -> TokenParser<Vec<Spanned<AstDecl>>> {
//     let type_def_fn = just(Token::Ctrl(':')).ignore_then(type_parser());

//     let r#fn = one_of::<_, _, Simple<Token>>(vec![Token::Extern, Token::Pub])
//         .repeated()
//         .then_ignore(just(Token::Fn))
//         .map(|t| (t.contains(&Token::Extern), t.contains(&Token::Pub)));

//     let raw_prototype = r#fn
//         .clone()
//         .then(identifier().or(select! { Token::Op(x) => x.to_string() }))
//         .then(type_parameter_parser().or_not())
//         .then(
//             spanned_identifier()
//                 .then(type_def_fn.clone())
//                 .map(|(name, ty)| AstTypedIdentifier { name, ty })
//                 .separated_by(just(Token::Ctrl(',')))
//                 .delimited_by(just(Token::Ctrl('(')), just(Token::Ctrl(')'))),
//         )
//         .then(type_def_fn.clone().or_not())
//         .map_with_span(
//             |(((((is_extern, is_pub), name), generic_params), params), ty), span| {
//                 (
//                     AstPrototype {
//                         name,
//                         params,
//                         ty,
//                         is_extern,
//                         is_pub,
//                         generic_params: generic_params.unwrap_or_default(),
//                     },
//                     span,
//                 )
//             },
//         );

//     let prototype = raw_prototype.clone().then_ignore(just(Token::Ctrl(';')));

//     let r#fn = raw_prototype
//         .clone()
//         .then(
//             decl_parser()
//                 .repeated()
//                 .delimited_by(just(Token::Ctrl('{')), just(Token::Ctrl('}'))),
//         )
//         .map_with_span(|(prototype, body), span| (AstFunction { prototype, body }, span))
//         .labelled("Function");

//     let valueless_let = just(Token::Let)
//         .ignore_then(spanned_identifier().then(just(Token::Ctrl(':')).ignore_then(type_parser())))
//         .then_ignore(just(Token::Ctrl(';')))
//         .map(|(name, ty)| AstTypedIdentifier { name, ty });

//     let struct_let = valueless_let
//         .clone()
//         .map_with_span(|ty, span| (AstStructBody::Let(ty), span))
//         .labelled("Struct Let");

//     let struct_type_alias = just(Token::Type)
//         .ignore_then(
//             spanned_identifier()
//                 .then_ignore(just(Token::Op("=".to_string())))
//                 .then(type_parser())
//                 .map(|(name, ty)| AstTypedIdentifier { name, ty }),
//         )
//         .then_ignore(just(Token::Ctrl(';')))
//         .map_with_span(|ty, span| (AstStructBody::Type(ty), span));

//     let struct_methods = r#fn
//         .clone()
//         .map(|(f, s)| (AstStructBody::Fn((f, s.clone())), s));

//     let struct_body = choice((struct_let, struct_methods, struct_type_alias)).repeated();

//     let r#struct = just(Token::Struct)
//         .ignore_then(identifier())
//         .then(type_parameter_parser().or_not())
//         .then(
//             just(Token::Ctrl(':'))
//                 .ignore_then(type_parser().separated_by(just(Token::Ctrl(','))))
//                 .or_not(),
//         )
//         .then_ignore(just(Token::Ctrl('{')))
//         .then(struct_body.clone())
//         .then_ignore(just(Token::Ctrl('}')))
//         .map_with_span(|(((name, generic_params), protocols), struct_body), s| {
//             let (type_aliases, methods, fields) = struct_body.into_iter().fold(
//                 (Vec::new(), Vec::new(), Vec::new()),
//                 |(mut ta, mut m, mut f), body| {
//                     match body.0 {
//                         AstStructBody::Type(ty) => ta.push(ty),
//                         AstStructBody::Let(ty) => f.push(ty),
//                         AstStructBody::Fn(f) => m.push(f),
//                     }
//                     (ta, m, f)
//                 },
//             );

//             (
//                 AstDecl::Struct((
//                     AstStruct {
//                         name,
//                         type_aliases,
//                         methods,
//                         fields,
//                         generic_params: generic_params.unwrap_or_default(),
//                         protocols: protocols.unwrap_or_default(),
//                     },
//                     s.clone(),
//                 )),
//                 s,
//             )
//         });

//     let protocol_let = valueless_let.map_with_span(|ty, span| (AstProtocolBody::Let(ty), span));
//     let protocol_proto = prototype
//         .clone()
//         .map(|(p, s)| (AstProtocolBody::Proto((p, s.clone())), s));

//     let protocol_type = just(Token::Type)
//         .ignore_then(
//             spanned_identifier()
//                 .then_ignore(just(Token::Op("=".to_string())))
//                 .then(type_parser())
//                 .map(|(name, ty)| AstTypedIdentifier { name, ty }),
//         )
//         .then_ignore(just(Token::Ctrl(';')))
//         .map_with_span(|ty, span| (AstProtocolBody::Type(ty), span));

//     let protocol_body = choice((protocol_let, protocol_proto, protocol_type)).repeated();

//     let protocol = just(Token::Protocol)
//         .ignore_then(identifier())
//         .then_ignore(just(Token::Ctrl('{')))
//         .then(protocol_body)
//         .then_ignore(just(Token::Ctrl('}')))
//         .map_with_span(|(name, protocol_body), span| {
//             let (type_aliases, prototypes, fields) = protocol_body.into_iter().fold(
//                 (Vec::new(), Vec::new(), Vec::new()),
//                 |(mut ta, mut p, mut f), body| {
//                     match body.0 {
//                         AstProtocolBody::Type(ty) => ta.push(ty),
//                         AstProtocolBody::Let(ty) => f.push(ty),
//                         AstProtocolBody::Proto(pt) => p.push(pt),
//                     }
//                     (ta, p, f)
//                 },
//             );

//             (
//                 AstDecl::Protocol {
//                     name,
//                     type_aliases,
//                     prototypes,
//                     fields,
//                 },
//                 span,
//             )
//         });

//     let import = just(Token::Import)
//         .ignore_then(identifier().repeated().map_with_span(|f, s| (f, s)))
//         .then(just(Token::As).ignore_then(identifier()))
//         .then_ignore(just(Token::Ctrl(';')))
//         .map_with_span(|(file, r#as), span| (AstDecl::Import(file, r#as), span));

//     let r#type = just(Token::Type)
//         .ignore_then(
//             spanned_identifier()
//                 .then_ignore(just(Token::Op("=".to_string())))
//                 .then(type_parser())
//                 .map(|(name, ty)| AstTypedIdentifier { name, ty }),
//         )
//         .then_ignore(just(Token::Ctrl(';')))
//         .map_with_span(|ty, span| (AstDecl::Type(ty), span));

//     choice((
//         r#fn.map(|(f, s)| (AstDecl::Fn((f, s.clone())), s)),
//         prototype.map(|(p, s)| (AstDecl::Prototype((p, s.clone())), s)),
//         import,
//         r#struct,
//         protocol,
//         r#type,
//     ))
//     .repeated()
//     .then_ignore(end())
//     .boxed()
// }

use std::fmt;

use chumsky::prelude::*;

use crate::{lexer::Token, Span, Spanned};

#[derive(Clone, Debug)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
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
pub enum UnaryOp {
    Neg,
    Not,
    Pos,
}

impl fmt::Display for BinOp {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            BinOp::Add => write!(f, "+"),
            BinOp::Sub => write!(f, "-"),
            BinOp::Mul => write!(f, "*"),
            BinOp::Div => write!(f, "/"),
            BinOp::Mod => write!(f, "%"),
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
pub struct AstType {
    pub name: String,
    pub generic_params: Vec<Spanned<AstType>>,
}

impl PartialEq for AstType {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.generic_params == other.generic_params
    }
}

#[derive(Clone, Debug)]
pub enum AstValue {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Char(char),
}

#[derive(Clone, Debug)]
pub enum AstExpr {
    Value(AstValue),
    Var(String),
    Array(Vec<Spanned<Self>>),
    UnaryOp(UnaryOp, Box<Spanned<Self>>),
    BinOp(Box<Spanned<Self>>, BinOp, Box<Spanned<Self>>),
    Call(
        Box<Spanned<Self>>,
        Vec<Spanned<AstType>>,
        Vec<Spanned<Self>>,
    ),
    Index(Box<Spanned<Self>>, Box<Spanned<Self>>),
    Access(Box<Spanned<Self>>, Spanned<String>),
    StructInstantiation(
        Spanned<String>,
        Vec<Spanned<AstType>>,
        Vec<(Spanned<String>, Spanned<AstExpr>)>,
    ),
    Ternary {
        cond: Box<Spanned<Self>>,
        then: Box<Spanned<Self>>,
        r#else: Box<Spanned<Self>>,
    },
}

#[derive(Clone, Debug)]
pub struct AstPrototype {
    pub name: Spanned<String>,
    pub params: Vec<AstTypedIdentifier>,
    pub ty: Option<Spanned<AstType>>,
    pub is_extern: bool,
    pub is_pub: bool,
    pub generic_params: Vec<Spanned<String>>,
}

impl PartialEq for AstPrototype {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.is_extern == other.is_extern
            && self.is_pub == other.is_pub
            && format!("{:?}", self.ty) == format!("{:?}", other.ty) // TODO: fix this 😭
            && self.generic_params.len() == other.generic_params.len()
            && self.generic_params.iter().all(|a| {
                other
                    .generic_params
                    .iter()
                    .any(|b| a.0 == b.0)
            })
            && self.params.len() == other.params.len()
            && self
                .params
                .iter()
                .zip(other.params.iter())
                .all(|(a, b)| a == b)
    }
}

#[derive(Clone, Debug)]
pub struct AstTypedIdentifier {
    pub name: Spanned<String>,
    pub ty: Spanned<AstType>,
}

impl PartialEq for AstTypedIdentifier {
    fn eq(&self, other: &Self) -> bool {
        self.name.0 == other.name.0 && self.ty.0 == other.ty.0
    }
}

#[derive(Clone, Debug)]
pub struct AstFunction {
    pub prototype: Spanned<AstPrototype>,
    pub body: Vec<Spanned<AstDecl>>,
}

#[derive(Clone, Debug)]
pub enum AstStructBody {
    Type(AstTypedIdentifier),
    Let(AstTypedIdentifier),
    Fn(Spanned<AstFunction>),
}

#[derive(Clone, Debug)]
pub enum AstProtocolBody {
    Type(AstTypedIdentifier),
    Let(AstTypedIdentifier),
    Proto(Spanned<AstPrototype>),
}

#[derive(Clone, Debug)]
pub struct AstStruct {
    pub name: String,
    pub type_aliases: Vec<AstTypedIdentifier>,
    pub methods: Vec<Spanned<AstFunction>>,
    pub fields: Vec<AstTypedIdentifier>,
    pub generic_params: Vec<Spanned<String>>,
    pub protocols: Vec<Spanned<String>>,
}

#[derive(Clone, Debug)]
pub struct AstProtocol {
    pub name: String,
    pub type_aliases: Vec<AstTypedIdentifier>,
    pub prototypes: Vec<Spanned<AstPrototype>>,
    pub fields: Vec<AstTypedIdentifier>,
}

#[derive(Clone, Debug)]
pub enum AstDecl {
    If {
        cond: Spanned<AstExpr>,
        body: Vec<Spanned<Self>>,
        r#else: Option<Box<Spanned<Self>>>,
    },
    Else(Vec<Spanned<Self>>),
    Return(Option<Spanned<AstExpr>>),
    While(Spanned<AstExpr>, Vec<Spanned<Self>>),
    For {
        init: Box<Spanned<Self>>,
        cond: Spanned<AstExpr>,
        inc: Box<Spanned<Self>>,
        body: Vec<Spanned<Self>>,
    },
    Break,
    Continue,
    Let(Spanned<String>, Spanned<AstExpr>, Option<Spanned<AstType>>),
    Assign(Spanned<AstExpr>, Spanned<AstExpr>),
    Expr(Spanned<AstExpr>),
    Prototype(Spanned<AstPrototype>),
    Fn(Spanned<AstFunction>),
    Import(Spanned<Vec<String>>, String),
    Struct(Spanned<AstStruct>),
    Protocol(Spanned<AstProtocol>),
    Type(AstTypedIdentifier),
}

fn identifier() -> impl Parser<Token, String, Error = Simple<Token>> + Clone {
    select! { Token::Ident(ident) => ident.clone() }.labelled("Identifier")
}

fn spanned_identifier() -> impl Parser<Token, Spanned<String>, Error = Simple<Token>> + Clone {
    identifier().map_with_span(|i, s: Span| (i, s))
}

fn value_parser() -> impl Parser<Token, AstValue, Error = Simple<Token>> + Clone {
    select! {
        Token::Bool(i) => AstValue::Bool(i),
        Token::Int(i) => AstValue::Int(i.parse().unwrap()),
        Token::Float(i) => AstValue::Float(i.parse().unwrap()),
        Token::Str(i) => AstValue::Str(i),
        Token::Char(i) => AstValue::Char(i)
    }
    .labelled("AstValue")
}

fn expr_parser() -> impl Parser<Token, Spanned<AstDecl>, Error = Simple<Token>> + Clone {
    let expr = recursive(|expr| {
        let val = value_parser().map_with_span(|exp, span: Span| (AstExpr::Value(exp), span));

        let array = expr
            .clone()
            .separated_by(just(Token::Ctrl(',')))
            .delimited_by(just(Token::Ctrl('[')), just(Token::Ctrl(']')))
            .map_with_span(|items, span| (AstExpr::Array(items), span))
            .labelled("Array");

        let struct_declare = spanned_identifier()
            .then(
                spanned_identifier()
                    .then_ignore(just(Token::Ctrl(':')))
                    .then(expr.clone())
                    .separated_by(just(Token::Ctrl(',')))
                    .delimited_by(just(Token::Ctrl('{')), just(Token::Ctrl('}'))),
            )
            .then(expr_type_param_parser().or_not())
            .map_with_span(|((name, fields), generic_params), span| {
                (
                    AstExpr::StructInstantiation(name, generic_params.unwrap_or(vec![]), fields),
                    span,
                )
            });

        let var = identifier().map_with_span(|ident, span: Span| (AstExpr::Var(ident), span));

        let ternary = expr
            .clone()
            .delimited_by(just(Token::If), just(Token::Then))
            .then(expr.clone())
            .then_ignore(just(Token::Else))
            .then(expr.clone())
            .map_with_span(|((cond, then), r#else), span| {
                (
                    AstExpr::Ternary {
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
            .or(struct_declare)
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
                    AstExpr::Index(Box::new(arr), Box::new((idx.0, idx.1.clone()))),
                    idx.1,
                )
            });

        let access = idx
            .clone()
            .then(
                just(Token::Ctrl('.'))
                    .ignore_then(spanned_identifier())
                    .repeated(),
            )
            .foldl(|a, b| (AstExpr::Access(Box::new(a), b.clone()), b.1));

        // let call = access
        //     .clone()
        //     .then(expr_type_param_parser().or_not())
        //     .then(
        //         expr.clone()
        //             .separated_by(just(Token::Ctrl(',')))
        //             .delimited_by(just(Token::Ctrl('(')), just(Token::Ctrl(')'))),
        //     )
        //     .foldl(|((n, t), a),s| (AstExpr::Call(Box::new(n), t.unwrap_or(vec![]), a), Span::default()))
        //     .labelled("Function call");

        let call = access
            .clone()
            .then(
                just(Token::Ctrl('('))
                    .ignore_then(
                        expr.clone().separated_by(just(Token::Ctrl(','))).or_not(), // Handle the possibility of no arguments
                    )
                    .then_ignore(just(Token::Ctrl(')')))
                    .map(|args| args.unwrap_or_else(Vec::new)) // Convert `Option<Vec<_>>` to `Vec<_>`
                    .repeated(),
            )
            .foldl(|callee, args| {
                let span = callee.1.start..args.last().map_or(callee.1.end, |arg| arg.1.end);
                (
                    AstExpr::Call(Box::new(callee), vec![], args), // Assuming no type parameters for now
                    span,
                )
            });

        let not = just(Token::Op('!'.to_string()))
            .repeated()
            .then(call)
            .foldr(|_, rhs| {
                (
                    AstExpr::UnaryOp(UnaryOp::Not, Box::new((rhs.0, rhs.1.clone()))),
                    rhs.1,
                )
            }); // TODO

        let pos = just(Token::Op('+'.to_string()))
            .repeated()
            .then(not)
            .foldr(|_, rhs| {
                (
                    AstExpr::UnaryOp(UnaryOp::Pos, Box::new((rhs.0, rhs.1.clone()))),
                    rhs.1,
                )
            }); // TODO

        let unary = just(Token::Op('-'.to_string()))
            .repeated()
            .then(pos)
            .foldr(|_, rhs| {
                (
                    AstExpr::UnaryOp(UnaryOp::Neg, Box::new((rhs.0, rhs.1.clone()))),
                    rhs.1,
                )
            }); // TODO

        let op = just(Token::Op('/'.to_string()))
            .to(BinOp::Div)
            .or(just(Token::Op('*'.to_string())).to(BinOp::Mul))
            .or(just(Token::Op('%'.to_string())).to(BinOp::Mod));

        let product = unary
            .clone()
            .then(op.then(unary).repeated())
            .foldl(|lhs, (op, rhs)| {
                let span = lhs.1.start..rhs.1.end;
                (AstExpr::BinOp(Box::new(lhs), op, Box::new(rhs)), span)
            });

        let op = just(Token::Op('+'.to_string()))
            .to(BinOp::Add)
            .or(just(Token::Op('-'.to_string())).to(BinOp::Sub));

        let sum = product
            .clone()
            .then(op.then(product).repeated())
            .foldl(|lhs, (op, rhs)| {
                let span = lhs.1.start..rhs.1.end;
                (AstExpr::BinOp(Box::new(lhs), op, Box::new(rhs)), span)
            });

        let op = just(Token::Op("==".to_string()))
            .to(BinOp::EQ)
            .or(just(Token::Op("!=".to_string()))
                .to(BinOp::NE)
                .or(just(Token::Op(">".to_string()))
                    .to(BinOp::GT)
                    .or(just(Token::Op("<".to_string())).to(BinOp::LT))
                    .or(just(Token::Op(">=".to_string()))
                        .to(BinOp::GE)
                        .or(just(Token::Op("<=".to_string())).to(BinOp::LE)))));

        let comp = sum
            .clone()
            .then(op.then(sum).repeated())
            .foldl(|lhs, (op, rhs)| {
                let span = lhs.1.start..rhs.1.end;
                (AstExpr::BinOp(Box::new(lhs), op, Box::new(rhs)), span)
            });

        let op = just(Token::Op('&'.to_string()))
            .then(just(Token::Op('&'.to_string())))
            .to(BinOp::And)
            .or(just(Token::Op("||".to_owned())).to(BinOp::Or));

        let and_or = comp
            .clone()
            .then(op.then(comp).repeated())
            .foldl(|lhs, (op, rhs)| {
                let span = lhs.1.start..rhs.1.end;
                (AstExpr::BinOp(Box::new(lhs), op, Box::new(rhs)), span)
            });

        and_or
    });

    recursive(|decl| {
        let block = decl
            .repeated()
            .delimited_by(just(Token::Ctrl('{')), just(Token::Ctrl('}')));

        let r#let = just(Token::Let)
            .ignore_then(
                spanned_identifier()
                    .then(just(Token::Ctrl(':')).ignore_then(type_parser()).or_not()),
            )
            .then_ignore(just(Token::Op('='.to_string())))
            .then(expr.clone())
            .then_ignore(just(Token::Ctrl(';')))
            .map_with_span(|((name, r#type), rhs), span| (AstDecl::Let(name, rhs, r#type), span))
            .labelled("Let");

        let r#return = just(Token::Ret)
            .ignore_then(expr.clone().or_not())
            .then_ignore(just(Token::Ctrl(';')))
            .map_with_span(|e, s| (AstDecl::Return(e), s))
            .labelled("Return");

        let r#if = recursive(|r#if| {
            let then = r#if
                .or(block.clone().map_with_span(|e, s| (AstDecl::Else(e), s)))
                .map(|e| Box::new(e));

            just(Token::If)
                .ignore_then(expr.clone())
                .then(block.clone())
                .then(just(Token::Else).ignore_then(then).or_not())
                .map_with_span(|((cond, body), r#else), s| (AstDecl::If { cond, body, r#else }, s))
        })
        .labelled("If statement");

        let r#while = just(Token::While)
            .ignore_then(expr.clone())
            .then(block.clone())
            .map_with_span(|(cond, body), span| (AstDecl::While(cond, body), span));

        let assign_without_semi = expr
            .clone()
            .then_ignore(just(Token::Op('='.to_string())))
            .then(expr.clone())
            .map_with_span(|(var, val), span| (AstDecl::Assign(var, val), span));

        let r#for = just(Token::For)
            .ignore_then(r#let.clone())
            .then(expr.clone())
            .then_ignore(just(Token::Ctrl(';')))
            .then(assign_without_semi.clone())
            .then(block)
            .map_with_span(|(((init, cond), inc), body), span| {
                (
                    AstDecl::For {
                        init: Box::new(init),
                        cond,
                        inc: Box::new(inc),
                        body,
                    },
                    span,
                )
            });

        let r#break = just(Token::Break)
            .then_ignore(just(Token::Ctrl(';')))
            .map_with_span(|_, span| (AstDecl::Break, span));
        let r#continue = just(Token::Continue)
            .then_ignore(just(Token::Ctrl(';')))
            .map_with_span(|_, span| (AstDecl::Continue, span));

        let assign = assign_without_semi.then_ignore(just(Token::Ctrl(';')));

        r#return
            .or(r#let)
            .or(r#if)
            .or(r#while)
            .or(r#for)
            .or(r#break)
            .or(r#continue)
            .or(assign)
            .or(expr
                .then_ignore(just(Token::Ctrl(';')))
                .map_with_span(|e, s| (AstDecl::Expr(e), s)))
    })
}

fn type_parser() -> impl Parser<Token, Spanned<AstType>, Error = Simple<Token>> + Clone {
    recursive(|r#type| {
        // Example Array<String> or Box<String, String>
        identifier()
            .then(
                just(Token::Op("<".to_string()))
                    .ignore_then(r#type.clone())
                    .separated_by(just(Token::Ctrl(',')))
                    .delimited_by(
                        just(Token::Op("<".to_string())),
                        just(Token::Op(">".to_string())),
                    )
                    .or_not(),
            )
            .map_with_span(|(name, params), span| {
                (
                    AstType {
                        name,
                        generic_params: params.unwrap_or(vec![]),
                    },
                    span,
                )
            })
    })
}

fn expr_type_param_parser(
) -> impl Parser<Token, Vec<Spanned<AstType>>, Error = Simple<Token>> + Clone {
    type_parser().repeated().delimited_by(
        just(Token::Op("<".to_string())),
        just(Token::Op(">".to_string())),
    )
}

fn type_parameter_parser() -> impl Parser<Token, Vec<Spanned<String>>, Error = Simple<Token>> + Clone
{
    spanned_identifier().repeated().delimited_by(
        just(Token::Op("<".to_string())),
        just(Token::Op(">".to_string())),
    )
}

pub fn parser() -> impl Parser<Token, Vec<Spanned<AstDecl>>, Error = Simple<Token>> + Clone {
    let type_def_fn = just(Token::Ctrl(':')).ignore_then(type_parser());

    let r#fn = one_of::<_, _, Simple<Token>>(vec![Token::Extern, Token::Pub])
        .repeated()
        .then_ignore(just(Token::Fn))
        .map(|t| (t.contains(&Token::Extern), t.contains(&Token::Pub)));

    let raw_prototype = r#fn
        .clone()
        .then(
            identifier()
                .or(select! {
                    Token::Op(x) => x.to_string()
                })
                .map_with_span(|i, s| (i, s)),
        )
        .then(type_parameter_parser().or_not())
        .then(
            spanned_identifier()
                .then(type_def_fn.clone())
                .map(|(name, ty)| AstTypedIdentifier { name, ty })
                .separated_by(just(Token::Ctrl(',')))
                .delimited_by(just(Token::Ctrl('(')), just(Token::Ctrl(')'))),
        )
        .then(type_def_fn.clone().or_not())
        .map_with_span(
            |(((((is_extern, is_pub), name), generic_params), params), ty), span| {
                (
                    AstPrototype {
                        name,
                        params,
                        ty,
                        is_extern,
                        is_pub,
                        generic_params: generic_params.unwrap_or(vec![]),
                    },
                    span,
                )
            },
        );

    let prototype = raw_prototype.clone().then_ignore(just(Token::Ctrl(';')));

    let r#fn = raw_prototype
        .clone()
        .then(
            expr_parser()
                .repeated()
                .delimited_by(just(Token::Ctrl('{')), just(Token::Ctrl('}'))),
        )
        .map_with_span(|(prototype, body), span| (AstFunction { prototype, body }, span))
        .labelled("Function");

    let valueless_let = just(Token::Let)
        .ignore_then(spanned_identifier().then(just(Token::Ctrl(':')).ignore_then(type_parser())))
        .then_ignore(just(Token::Ctrl(';')))
        .map(|(name, ty)| AstTypedIdentifier { name, ty });

    let struct_let = valueless_let
        .clone()
        .map_with_span(|ty, span| (AstStructBody::Let(ty), span))
        .labelled("Struct Let");

    let struct_type_alias = just(Token::Type)
        .ignore_then(
            spanned_identifier()
                .then_ignore(just(Token::Op("=".to_string())))
                .then(type_parser())
                .map(|(name, ty)| AstTypedIdentifier { name, ty }),
        )
        .then_ignore(just(Token::Ctrl(';')))
        .map_with_span(|ty, span| (AstStructBody::Type(ty), span));

    let struct_methods = r#fn
        .clone()
        .map(|(f, s)| (AstStructBody::Fn((f, s.clone())), s));
    let struct_body = struct_let
        .or(struct_methods)
        .or(struct_type_alias)
        .repeated();

    let r#struct = just(Token::Struct)
        .ignore_then(identifier())
        .then(type_parameter_parser().or_not())
        .then(
            just(Token::Ctrl(':'))
                .ignore_then(spanned_identifier().separated_by(just(Token::Ctrl(','))))
                .or_not(),
        )
        .then_ignore(just(Token::Ctrl('{')))
        .then(struct_body.clone())
        .then_ignore(just(Token::Ctrl('}')))
        .map_with_span(|(((name, generic_params), protocols), struct_body), s| {
            let mut type_aliases = vec![];
            let mut methods = vec![];
            let mut fields = vec![];

            for body in struct_body.iter() {
                match &body.0 {
                    AstStructBody::Type(ty) => type_aliases.push(ty.clone()),
                    AstStructBody::Let(ty) => fields.push(ty.clone()),
                    AstStructBody::Fn(f) => methods.push(f.clone()),
                }
            }

            (
                AstDecl::Struct((
                    AstStruct {
                        name,
                        type_aliases,
                        methods,
                        fields,
                        generic_params: generic_params.unwrap_or(vec![]),
                        protocols: protocols.unwrap_or(vec![]),
                    },
                    s.clone(),
                )),
                s,
            )
        });

    let protocol_let = valueless_let.map_with_span(|ty, span| (AstProtocolBody::Let(ty), span));
    let protocol_proto = prototype
        .clone()
        .map(|(p, s)| (AstProtocolBody::Proto((p, s.clone())), s));

    let protocol_type = just(Token::Type)
        .ignore_then(
            spanned_identifier()
                .then_ignore(just(Token::Op("=".to_string())))
                .then(type_parser())
                .map(|(name, ty)| AstTypedIdentifier { name, ty }),
        )
        .then_ignore(just(Token::Ctrl(';')))
        .map_with_span(|ty, span| (AstProtocolBody::Type(ty), span));

    let protocol_body = protocol_let.or(protocol_proto).or(protocol_type).repeated();

    let protocol = just(Token::Protocol)
        .ignore_then(identifier())
        .then_ignore(just(Token::Ctrl('{')))
        .then(protocol_body)
        .then_ignore(just(Token::Ctrl('}')))
        .map_with_span(|(name, protocol_body), span| {
            let mut type_aliases = vec![];
            let mut prototypes = vec![];
            let mut fields = vec![];

            for body in protocol_body.iter() {
                match &body.0 {
                    AstProtocolBody::Type(ty) => type_aliases.push(ty.clone()),
                    AstProtocolBody::Let(ty) => fields.push(ty.clone()),
                    AstProtocolBody::Proto(p) => prototypes.push(p.clone()),
                }
            }

            (
                AstDecl::Protocol((
                    AstProtocol {
                        name,
                        type_aliases,
                        prototypes,
                        fields,
                    },
                    span.clone(),
                )),
                span,
            )
        });

    let import = just(Token::Import)
        .ignore_then(identifier().repeated().map_with_span(|f, s| (f, s)))
        .then(just(Token::As).ignore_then(identifier()))
        .then_ignore(just(Token::Ctrl(';')))
        .map_with_span(|(file, r#as), span| (AstDecl::Import(file, r#as), span));

    let r#type = just(Token::Type)
        .ignore_then(
            spanned_identifier()
                .then_ignore(just(Token::Op("=".to_string())))
                .then(type_parser())
                .map(|(name, ty)| AstTypedIdentifier { name, ty }),
        )
        .then_ignore(just(Token::Ctrl(';')))
        .map_with_span(|ty, span| (AstDecl::Type(ty), span));

    r#fn.map(|(f, s)| (AstDecl::Fn((f, s.clone())), s))
        .or(prototype.map(|(p, s)| (AstDecl::Prototype((p, s.clone())), s)))
        .or(import)
        .or(r#struct)
        .or(protocol)
        .or(r#type)
        .repeated()
        .then_ignore(end())
}
