use ariadne::{Color, Label, Report, ReportKind, Source};
use errors::{FileId, Located, SemanticError, SimpleSpan};
use syntax::{ast::Stmt, type_provider::TypeStorage};

pub mod analyzer;
pub mod desugar;
pub mod hoisting_main;
pub mod lambda_lift;
pub mod liveness;

pub use analyzer::Analyzer;

pub fn semantic_processing(
    ast: &mut Vec<Stmt>,
    file_id: FileId,
    type_store: TypeStorage,
    analyze_only: bool,
) -> Result<TypeStorage, Vec<Located<SemanticError>>> {
    // 1. Semantic Analysis (must run first to build symbol table)
    let type_store = analyzer::analysis(ast, file_id.clone(), type_store)?;

    

    // 2. Liveness Analysis
    let drop_map = liveness::LivenessAnalyzer::new(&type_store, file_id.clone()).analyze(ast);

    // 3. Desugaring
    let type_store = desugar::desugar(ast, file_id.clone(), type_store, &drop_map).map_err(|e| vec![e])?;

if analyze_only {
        for stmt in ast {
            println!("{}", stmt);
        }
        return Ok(type_store);
    }

    // 4. Hoisting Main
    let type_store =
        hoisting_main::hoist_main(ast, file_id.clone(), type_store).map_err(|e| vec![e])?;



    // 5. Lambda Lifting
    lambda_lift::lambda_lift(ast, file_id).map_err(|e| vec![e])?;

    Ok(type_store)
}
