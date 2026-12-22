use ariadne::{Report, Source};
use codegen::compiler::Compiler;
use console::{Emoji, style};
use errors::{IntoDiagnosticReport, error_report};
use semantic::semantic_processing;
use std::{collections::HashMap, path::Path};

mod api_docs;
mod modules;
pub mod packages;
use syntax::{SourceOrigin, parse_source, type_provider::TypeStorage};
type ReportTy = Report<'static, errors::SimpleSpan>;

struct SourceCache<'a> {
    sources: &'a HashMap<String, Source<String>>,
}

impl<'a> ariadne::Cache<&'static str> for SourceCache<'a> {
    type Storage = String;

    fn fetch(&mut self, id: &&'static str) -> Result<&Source<Self::Storage>, impl std::fmt::Debug> {
        let id_str: &'static str = id;
        match self.sources.get(id_str) {
            Some(source) => Ok(source),
            None => Err(Box::new(format!(
                "Failed to fetch source for file: {}",
                id_str
            ))),
        }
    }

    fn display<'b>(&self, id: &'b &'static str) -> Option<impl std::fmt::Display + 'b> {
        Some(Box::new(*id))
    }
}

static LEXICAL: Emoji<'_, '_> = Emoji("🔍  ", "");
static SEMANTIC: Emoji<'_, '_> = Emoji("🧠  ", "");
static COMPILING: Emoji<'_, '_> = Emoji("📦  ", "");
static FILE_OUT: Emoji<'_, '_> = Emoji("📄 ", "->");
include!(concat!(env!("OUT_DIR"), "/stdlib.rs"));

type SourceMap = HashMap<String, Source<String>>;
type Diagnostics = (Vec<ReportTy>, SourceMap);

pub fn compile_file(
    file_name: &Path,
    opt_level: &str,
    verbose: bool,
    parse_only: bool,
    analyze_only: bool,
) -> Result<Option<Compiler>, Diagnostics> {
    compile(
        file_name,
        None,
        opt_level,
        verbose,
        parse_only,
        analyze_only,
    )
}

pub fn compile_project_file(
    file_name: &Path,
    project: &packages::Project,
    opt_level: &str,
    verbose: bool,
    parse_only: bool,
    analyze_only: bool,
) -> Result<Option<Compiler>, Diagnostics> {
    compile(
        file_name,
        Some(project),
        opt_level,
        verbose,
        parse_only,
        analyze_only,
    )
}

fn compile(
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
            println!("{}", stmt);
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

    type_store =
        semantic_processing(&mut combined_ast, file, type_store, analyze_only).map_err(|errs| {
            let reports = errs
                .into_iter()
                .map(|err| err.to_diagnostic_report())
                .collect::<Vec<_>>();
            (reports, sources_map.clone())
        })?;

    if analyze_only {
        return Ok(None);
    }

    if verbose {
        println!("{} {}Compiling", style("[3/3]").bold().dim(), COMPILING);
    }

    let mut compiler = Compiler::new(opt_level, verbose, file, type_store);
    compiler
        .compile(combined_ast)
        .map_err(|err| (vec![err.to_diagnostic_report()], sources_map))?;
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
    let mut sources_map = HashMap::new();
    // A lexical filename such as "<std/int.rl>" is valid on Unix. Give
    // user sources absolute IDs so they cannot share an embedded-source ID.
    let absolute = std::path::absolute(file_name).map_err(|err| {
        let name = Box::leak(file_name.display().to_string().into_boxed_str());
        let span = errors::SimpleSpan::dummy(errors::FileId::new(name));
        let report = error_report(span)
            .with_message(format!("Cannot resolve {name}: {err}"))
            .finish();
        (
            vec![report],
            HashMap::from([(name.to_owned(), Source::from(String::new()))]),
        )
    })?;
    let err_fn: &'static str = Box::leak(absolute.display().to_string().into_boxed_str());
    if verbose {
        println!(
            "{} {}Loading standard library",
            style("[1/3]").bold().dim(),
            FILE_OUT
        );
    }
    let library = STDLIB
        .iter()
        .copied()
        .map(|(file, text)| (file, text, SourceOrigin::StandardLibrary));
    for (file, text, origin) in library {
        if verbose {
            println!("{} Parsing {file}", LEXICAL);
        }
        sources_map.insert(file.to_owned(), Source::from(text.to_owned()));
        let (ast, store) = match parse_source(file, text, type_store, origin) {
            Ok(parsed) => parsed,
            Err(err) => return Err((vec![err.to_diagnostic_report()], sources_map)),
        };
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
    semantic::analyzer::analysis(&mut program.statements, file, program.types).map_err(
        |errors| {
            (
                errors
                    .into_iter()
                    .map(|error| error.to_diagnostic_report())
                    .collect(),
                program.sources,
            )
        },
    )?;
    Ok(program
        .documentation
        .expect("documentation was requested")
        .render())
}

pub fn diagnostics((reports, sources): Diagnostics) -> String {
    let mut cache = SourceCache { sources: &sources };
    let mut output = Vec::new();
    for report in reports {
        report
            .write(&mut cache, &mut output)
            .expect("write diagnostic");
    }
    String::from_utf8_lossy(&output).into_owned()
}
