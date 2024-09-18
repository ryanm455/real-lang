#![feature(let_chains)]
//#![feature(type_alias_impl_trait)]
pub mod analysis;
pub mod enums;
pub mod lexer;
pub mod parser;

use chumsky::{prelude::Simple, Parser, Stream};
use lexer::{lexer as lexer_fn, Token};
use parser::{parser as parser_fn, AstDecl};

pub use enums::*;

pub type Error = Simple<String>;

pub fn lexer(source: &String) -> Result<Vec<Spanned<Token>>, Vec<Error>> {
    let (tokens, lex_errs) = lexer_fn().parse_recovery(source.as_str());

    if !lex_errs.is_empty() {
        return Err(lex_errs
            .iter()
            .map(|c| c.clone().map(|f| f.to_string()))
            .collect::<Vec<Error>>());
    }

    Ok(tokens.unwrap())
}

pub fn parser(
    tokens: &Vec<Spanned<Token>>,
    file_len: usize,
) -> Result<Vec<Spanned<AstDecl>>, Vec<Error>> {
    let (exprs, parse_errs) = parser_fn().parse_recovery(Stream::from_iter(
        file_len..file_len + 1,
        tokens.iter().cloned(),
    ));

    if !parse_errs.is_empty() {
        return Err(parse_errs
            .iter()
            .map(|tok| tok.clone().map(|f| f.to_string()))
            .collect::<Vec<Error>>());
    }

    Ok(exprs.unwrap())
}