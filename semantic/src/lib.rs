#![feature(box_into_inner)]
use chumsky::error::Simple;
use desugar::desugar;
use hoisting_main::hoist_main;
use lambda_lift::lambda_lift;
use name_resolution::resolve_names;
use syntax::ast::{self, Stmt};
use type_checker::check_types;

mod desugar;
mod hoisting_main;
mod lambda_lift;
mod name_resolution;
mod type_checker;

pub fn semantic_processing(ast: &mut Vec<Stmt>) -> Result<(), Vec<Simple<String>>> {
    resolve_names(ast)?;
    check_types(ast)?;
    desugar(ast)?;

    // these two are interchangeable pretty sure
    lambda_lift(ast);
    hoist_main(ast)?;

    *ast = ast
        .drain(..)
        .filter(|d| match &d {
            ast::Stmt::Fn(_) | ast::Stmt::GlobalDecl(_) | ast::Stmt::Prototype(_) => true,
            i => panic!("Desugar not completed properly. Found: {:?}", i),
        })
        .collect::<Vec<Stmt>>();

    Ok(())
}
