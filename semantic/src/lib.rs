use errors::{FileId, Located, SemanticError};
use syntax::{ast::Stmt, type_provider::TypeStorage};

pub mod analyzer;
pub mod desugar;
pub mod hoisting_main;
pub mod lambda_lift;
mod ownership;

pub use analyzer::Analyzer;

pub fn semantic_processing(
    ast: &mut Vec<Stmt>,
    file_id: FileId,
    type_store: TypeStorage,
    analyze_only: bool,
) -> Result<TypeStorage, Vec<Located<SemanticError>>> {
    let type_store = analyzer::analysis(ast, file_id, type_store)?;
    let mut type_store = desugar::desugar(ast, file_id, type_store).map_err(|e| vec![e])?;
    ownership::lower(ast, &mut type_store).map_err(|e| vec![e])?;

    if analyze_only {
        for stmt in ast {
            println!("{}", stmt);
        }
        return Ok(type_store);
    }

    let mut type_store =
        hoisting_main::hoist_main(ast, file_id, type_store).map_err(|e| vec![e])?;

    lambda_lift::lambda_lift(ast, file_id, &mut type_store).map_err(|e| vec![e])?;

    Ok(type_store)
}
