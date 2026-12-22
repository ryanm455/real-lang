use ariadne::Report;
use codegen::compiler::Compiler;
use errors::{Diagnostic, FileId, SimpleSpan, error_report};
pub use ir::OptLevel;
use semantic::semantic_processing;
use std::{borrow::Cow, collections::HashMap, path::Path};

mod api_docs;
mod modules;
pub mod packages;
use syntax::{SourceOrigin, parse_source, type_provider::TypeStorage};

type ReportTy = Report<'static, SimpleSpan>;
type SourceMap = HashMap<&'static str, Cow<'static, str>>;
type Diagnostics = (Vec<ReportTy>, SourceMap);

include!(concat!(env!("OUT_DIR"), "/stdlib.rs"));

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CompileMode {
    #[default]
    Build,
    ParseOnly,
    AnalyzeOnly,
}

#[derive(Default)]
pub struct CompileOptions<'a> {
    pub project: Option<&'a packages::Project>,
    pub opt_level: OptLevel,
    pub no_mir_opt: bool,
    pub verbose: bool,
    pub emit_ir: bool,
    pub emit_mir: bool,
    pub mode: CompileMode,
}

fn to_diagnostics(errs: impl IntoIterator<Item = Diagnostic>, sources: SourceMap) -> Diagnostics {
    (
        errs.into_iter().map(Diagnostic::to_report).collect(),
        sources,
    )
}

pub fn compile(
    file_name: &Path,
    options: CompileOptions<'_>,
) -> Result<Option<Compiler>, Diagnostics> {
    let (file, program) = load_program(file_name, options.project, options.verbose, false)?;
    let mut combined_ast = program.statements;
    let mut type_store = program.types;
    let sources_map = program.sources;

    if options.mode == CompileMode::ParseOnly {
        for stmt in combined_ast {
            println!("{stmt}");
        }
        return Ok(None);
    }

    if options.verbose {
        println!("[2/3] Running Semantic Analysis & Transformations");
    }

    let analyze_only = options.mode == CompileMode::AnalyzeOnly;
    type_store = semantic_processing(&mut combined_ast, file, type_store, analyze_only)
        .map_err(|errs| to_diagnostics(errs, sources_map.clone()))?;

    if analyze_only {
        return Ok(None);
    }

    if options.verbose {
        println!("[3/3] Compiling");
    }

    let program = if options.no_mir_opt {
        ir::build_reference(combined_ast, file, type_store)
    } else {
        ir::build(combined_ast, file, type_store, options.opt_level)
    }
    .map_err(|err| to_diagnostics([err], sources_map.clone()))?;
    let mut compiler = Compiler::new(options.opt_level, options.verbose, options.emit_ir, file);
    compiler
        .compile_ir(&program, options.emit_mir)
        .map_err(|err| to_diagnostics([err], sources_map))?;
    Ok(Some(compiler))
}

fn load_program(
    file_name: &Path,
    project: Option<&packages::Project>,
    verbose: bool,
    document: bool,
) -> Result<(FileId, modules::ParsedProgram), Diagnostics> {
    let mut type_store = TypeStorage::new();
    let mut combined_ast = Vec::new();
    let mut sources_map: SourceMap = HashMap::new();
    // A lexical filename such as "<std/int.rl>" is valid on Unix. Give
    // user sources absolute IDs so they cannot share an embedded-source ID.
    let absolute = std::path::absolute(file_name).map_err(|err| {
        let file = FileId::intern(&file_name.display().to_string());
        let name = file.as_str();
        let report = error_report(SimpleSpan::dummy(file))
            .with_message(format!("Cannot resolve {name}: {err}"))
            .finish();
        (vec![report], HashMap::from([(name, Cow::Borrowed(""))]))
    })?;
    let file = FileId::intern(&absolute.display().to_string());
    if verbose {
        println!("[1/3] Loading standard library");
    }
    for &(stdlib_file, text) in STDLIB {
        if verbose {
            println!("Parsing {stdlib_file}");
        }
        sources_map.insert(stdlib_file, Cow::Borrowed(text));
        let (ast, store) =
            parse_source(stdlib_file, text, type_store, SourceOrigin::StandardLibrary)
                .map_err(|err| to_diagnostics([err], sources_map.clone()))?;
        type_store = store;
        combined_ast.extend(ast);
    }

    let mut user = modules::load(
        &absolute,
        file,
        type_store,
        sources_map,
        verbose,
        project,
        document,
    )?;
    combined_ast.append(&mut user.statements);
    user.statements = combined_ast;
    Ok((file, user))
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
