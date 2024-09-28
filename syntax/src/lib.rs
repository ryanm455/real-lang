//#![feature(let_chains)]
//#![feature(type_alias_impl_trait)]
pub mod enums;
pub mod ast;
pub mod ty;

use ast::Stmt;
use lalrpop_util::lalrpop_mod;

pub use enums::*;

lalrpop_mod!(grammar);

pub fn parse(source: &String) -> Result<Vec<Stmt>, String> {
    let parser = grammar::ProgramParser::new();
    parser.parse(&source).map_err(|err| err.to_string())
}
