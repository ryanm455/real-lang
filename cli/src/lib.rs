use ariadne::{Report, ReportKind, Source};
use codegen::compiler::Compiler;
use console::{Emoji, style};
use errors::IntoDiagnosticReport;
use semantic::semantic_processing;
use std::{collections::HashMap, fs, path::Path};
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

type Diagnostics = (Vec<ReportTy>, HashMap<String, Source<String>>);

pub fn compile_file(
    file_name: &Path,
    opt_level: &str,
    verbose: bool,
    parse_only: bool,
    analyze_only: bool,
) -> Result<Option<Compiler>, Diagnostics> {
    let mut type_store = TypeStorage::new();
    let mut combined_ast = Vec::new();
    let mut sources_map = HashMap::new();
    let err_fn: &'static str = Box::leak(file_name.display().to_string().into_boxed_str());
    let source = fs::read_to_string(file_name).map_err(|err| {
        let span = errors::SimpleSpan::dummy(errors::FileId::new(err_fn));
        let report = Report::build(ReportKind::Error, span)
            .with_message(format!("Cannot read {err_fn}: {err}"))
            .finish();
        (
            vec![report],
            HashMap::from([(err_fn.to_string(), Source::from(String::new()))]),
        )
    })?;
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
    for (file, text, origin) in library.chain([(err_fn, source.as_str(), SourceOrigin::User)]) {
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

    type_store = semantic_processing(
        &mut combined_ast,
        errors::FileId::new(err_fn),
        type_store,
        analyze_only,
    )
    .map_err(|errs| {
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

    let mut compiler = Compiler::new(opt_level, verbose, errors::FileId::new(err_fn), type_store);
    compiler
        .compile(combined_ast)
        .map_err(|err| (vec![err.to_diagnostic_report()], sources_map))?;
    Ok(Some(compiler))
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
