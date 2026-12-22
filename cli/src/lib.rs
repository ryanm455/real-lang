use ariadne::Report;
use codegen::compiler::Compiler;
use console::{Emoji, style};
use errors::{IntoDiagnosticReport, error_report};
use semantic::semantic_processing;
use std::{borrow::Cow, collections::HashMap, path::Path};

mod api_docs;
mod modules;
pub mod packages;
use syntax::{SourceOrigin, parse_source, type_provider::TypeStorage};

type ReportTy = Report<'static, errors::SimpleSpan>;
type SourceMap = HashMap<&'static str, Cow<'static, str>>;
type Diagnostics = (Vec<ReportTy>, SourceMap);

static LEXICAL: Emoji<'_, '_> = Emoji("🔍  ", "");
static SEMANTIC: Emoji<'_, '_> = Emoji("🧠  ", "");
static COMPILING: Emoji<'_, '_> = Emoji("📦  ", "");
pub static FILE_OUT: Emoji<'_, '_> = Emoji("📄 ", "->");
include!(concat!(env!("OUT_DIR"), "/stdlib.rs"));

fn to_diagnostics<E: IntoDiagnosticReport>(
    errs: impl IntoIterator<Item = E>,
    sources: SourceMap,
) -> Diagnostics {
    (
        errs.into_iter().map(|err| err.to_diagnostic_report()).collect(),
        sources,
    )
}

pub fn compile(
    file_name: &Path,
    project: Option<&packages::Project>,
    opt_level: &str,
    verbose: bool,
    parse_only: bool,
    analyze_only: bool,
) -> Result<Option<Compiler>, Diagnostics> {
    let (file, program) = load_program(file_name, project, verbose, false)?;
    let mut combined_ast = program.statements;
    let mut type_store = program.types;
    let sources_map = program.sources;

    if parse_only {
        for stmt in combined_ast {
            println!("{stmt}");
        }
        return Ok(None);
    }

    if verbose {
        println!(
            "{} {}Running Semantic Analysis & Transformations",
            style("[2/3]").bold().dim(),
            SEMANTIC
        );
    }

    type_store = semantic_processing(&mut combined_ast, file, type_store, analyze_only)
        .map_err(|errs| to_diagnostics(errs, sources_map.clone()))?;

    if analyze_only {
        return Ok(None);
    }

    if verbose {
        println!("{} {}Compiling", style("[3/3]").bold().dim(), COMPILING);
    }

    let mut compiler = Compiler::new(opt_level, verbose, file, type_store);
    compiler
        .compile(combined_ast)
        .map_err(|err| to_diagnostics([err], sources_map))?;
    Ok(Some(compiler))
}

fn load_program(
    file_name: &Path,
    project: Option<&packages::Project>,
    verbose: bool,
    document: bool,
) -> Result<(errors::FileId, modules::ParsedProgram), Diagnostics> {
    let mut type_store = TypeStorage::new();
    let mut combined_ast = Vec::new();
    let mut sources_map: SourceMap = HashMap::new();
    // A lexical filename such as "<std/int.rl>" is valid on Unix. Give
    // user sources absolute IDs so they cannot share an embedded-source ID.
    let absolute = std::path::absolute(file_name).map_err(|err| {
        let name: &'static str = Box::leak(file_name.display().to_string().into_boxed_str());
        let span = errors::SimpleSpan::dummy(errors::FileId::new(name));
        let report = error_report(span)
            .with_message(format!("Cannot resolve {name}: {err}"))
            .finish();
        (vec![report], HashMap::from([(name, Cow::Borrowed(""))]))
    })?;
    let err_fn: &'static str = Box::leak(absolute.display().to_string().into_boxed_str());
    if verbose {
        println!(
            "{} {}Loading standard library",
            style("[1/3]").bold().dim(),
            FILE_OUT
        );
    }
    for &(file, text) in STDLIB {
        if verbose {
            println!("{LEXICAL} Parsing {file}");
        }
        sources_map.insert(file, Cow::Borrowed(text));
        let (ast, store) = parse_source(file, text, type_store, SourceOrigin::StandardLibrary)
            .map_err(|err| to_diagnostics([err], sources_map.clone()))?;
        type_store = store;
        combined_ast.extend(ast);
    }

    let mut user = modules::load(
        &absolute,
        err_fn,
        type_store,
        sources_map,
        verbose,
        project,
        document,
    )?;
    combined_ast.append(&mut user.statements);
    user.statements = combined_ast;
    Ok((errors::FileId::new(err_fn), user))
}

pub fn generate_api_docs(
    file_name: &Path,
    project: Option<&packages::Project>,
) -> Result<String, Diagnostics> {
    let (file, mut program) = load_program(file_name, project, false, true)?;
    // Type-check the package but do not lower native code or print analysis logs.
    semantic::analyzer::analysis(&mut program.statements, file, program.types)
        .map_err(|errors| to_diagnostics(errors, program.sources))?;
    Ok(program
        .documentation
        .expect("documentation was requested")
        .render())
}

pub fn diagnostics((reports, sources): Diagnostics) -> String {
    let mut cache = ariadne::sources(sources);
    let mut output = Vec::new();
    for report in reports {
        report
            .write(&mut cache, &mut output)
            .expect("write diagnostic");
    }
    String::from_utf8_lossy(&output).into_owned()
}
