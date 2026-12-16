#[macro_use]
extern crate lazy_static;

use ariadne::{Color, Label, Report, ReportKind, Source};
use clap::Parser;
use codegen::compiler::Compiler;
use console::{style, Emoji};
use errors::{IntoDiagnosticReport, Located, SyntaxError};
use indicatif::HumanDuration;
use ir::compile_ir;
use semantic::semantic_processing;
use std::{
    collections::HashMap,
    fs::{self, read_to_string},
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::Mutex,
    time::Instant,
};
use syntax::{parse, type_provider::TypeStorage};

type ReportTy = Report<'static, errors::SimpleSpan>;

struct SourceCache<'a> {
    sources: &'a HashMap<String, Source<String>>,
}

impl<'a> ariadne::Cache<&'static str> for SourceCache<'a> {
    type Storage = String;

    fn fetch(&mut self, id: &&'static str) -> Result<&Source<Self::Storage>, impl std::fmt::Debug> {
        let id_str: &'static str = *id;
        match self.sources.get(id_str) {
            Some(source) => Ok(source),
            None => Err(Box::new(format!(
                "Failed to fetch source for file: {}",
                id_str
            ))),
        }
    }

    fn display(&self, id: &&'static str) -> Option<impl std::fmt::Display + 'static> {
        Some(Box::new(*id))
    }
}

#[derive(Parser, Debug)]
#[clap(about, version, author, bin_name = "real-lang")]
struct Args {
    // Input file to compile
    #[clap(value_parser)]
    input: PathBuf,

    // Emit IR
    #[clap(short, long)]
    emit_ir: bool,

    // Output file name (default: input file name without extension)
    #[clap(short, long, value_parser)]
    output: Option<PathBuf>,

    // Optimization level (0-3)
    #[clap(short = 'O', long, default_value = "none", possible_values=["none", "speed", "speed_and_size"])]
    opt_level: String,

    // Enable verbose output
    #[clap(short, long)]
    verbose: bool,

    // Only run the parser and print the AST
    #[clap(long)]
    parse_only: bool,

    #[clap(long)]
    analyze_only: bool,

    // Include paths for C imports
    #[clap(short = 'I', long = "include", value_parser, number_of_values = 1)]
    include_paths: Vec<PathBuf>,
}

static LEXICAL: Emoji<'_, '_> = Emoji("🔍  ", "");
static SEMANTIC: Emoji<'_, '_> = Emoji("🧠  ", "");
static PACKAGING: Emoji<'_, '_> = Emoji("🚚  ", "");
static COMPILING: Emoji<'_, '_> = Emoji("📦  ", "");
static FINISHED: Emoji<'_, '_> = Emoji("✨ ", ":)");
static FILE_OUT: Emoji<'_, '_> = Emoji("📄 ", "->");
static LINKING: Emoji<'_, '_> = Emoji("🔗 ", "");
static ERROR: Emoji<'_, '_> = Emoji("❌ ", "!");

lazy_static! {
    static ref C_IMPORTS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
}

static STD_LIB_PATH: &str = "std";

fn compile_file<'a, 'c>(
    file_name: &PathBuf,
    opt_level: &String,
    verbose: bool,
    parse_only: bool,
    analyze_only: bool,
) -> Result<Option<Compiler>, (Vec<ReportTy>, HashMap<String, Source<String>>)> {
    let mut type_store = TypeStorage::new();
    let mut combined_ast = Vec::new();
    let mut sources_map: HashMap<String, Source<String>> = HashMap::new();

    // 1. Load and Parse Standard Library Files
    if verbose {
        println!("\n{} Loading Standard Library", FILE_OUT);
    }

    let std_lib_dir = PathBuf::from(STD_LIB_PATH);
    let std_lib_dir_fn: &'static str =
        Box::leak(std_lib_dir.clone().display().to_string().into_boxed_str());
    for entry in fs::read_dir(&std_lib_dir).map_err(|err| {
        let mut reports = Vec::new();
        reports.push(
            Report::build(
                ReportKind::Error,
                errors::SimpleSpan::new(0, 0, errors::FileId::new(std_lib_dir_fn)),
            )
            .with_message(format!(
                "Failed to read standard library directory: {}",
                err
            ))
            .with_label(
                Label::new(errors::SimpleSpan::new(
                    0,
                    0,
                    errors::FileId::new(std_lib_dir_fn),
                ))
                .with_message("Failed to read standard library directory".to_string())
                .with_color(Color::Red),
            )
            .finish(),
        );
        (reports, sources_map.clone())
    })? {
        let entry = entry.map_err(|err| {
            let mut reports = Vec::new();
            reports.push(
                Report::build(
                    ReportKind::Error,
                    errors::SimpleSpan::new(0, 0, errors::FileId::new(std_lib_dir_fn)),
                )
                .with_message(format!("Failed to read directory entry: {}", err))
                .with_label(
                    Label::new(errors::SimpleSpan::new(
                        0,
                        0,
                        errors::FileId::new(std_lib_dir_fn),
                    ))
                    .with_message("Failed to read directory entry".to_string())
                    .with_color(Color::Red),
                )
                .finish(),
            );
            (reports, sources_map.clone())
        })?;
        let path = entry.path();

        if path.is_file() && path.extension().map_or(false, |ext| ext == "rl") {
            if verbose {
                println!("{} Parsing {}", LEXICAL, path.display());
            }
            let path_fn: &'static str =
                Box::leak(path.clone().display().to_string().into_boxed_str());
            let source = read_to_string(&path).map_err(|err| {
                let mut reports = Vec::new();
                reports.push(
                    Report::build(
                        ReportKind::Error,
                        errors::SimpleSpan::new(0, 0, errors::FileId::new(path_fn)),
                    )
                    .with_message(format!("Failed to read standard library file: {}", err))
                    .with_label(
                        Label::new(errors::SimpleSpan::new(0, 0, errors::FileId::new(path_fn)))
                            .with_message("Failed to read standard library file".to_string())
                            .with_color(Color::Red),
                    )
                    .finish(),
                );
                (reports, sources_map.clone())
            })?;
            sources_map.insert(path_fn.to_string(), Source::from(source.clone()));
            let (ast, new_type_store) = parse(path_fn, &source, type_store).map_err(|err: Located<SyntaxError>| {
                let mut reports = Vec::new();
                reports.push(err.to_diagnostic_report());
                (reports, sources_map.clone())
            })?;
            type_store = new_type_store;
            combined_ast.extend(ast);
        }
    }

    let err_fn: &'static str = Box::leak(file_name.clone().display().to_string().into_boxed_str());

    // 2. Load and Parse Main Input File
    let source = read_to_string(file_name).map_err(|err| {
        let mut reports = Vec::new();
        reports.push(
            Report::build(
                ReportKind::Error,
                errors::SimpleSpan::new(0, 0, errors::FileId::new(err_fn)),
            )
            .with_message(format!("Failed to read file: {}", err))
            .with_label(
                Label::new(errors::SimpleSpan::new(0, 0, errors::FileId::new(err_fn)))
                    .with_message("Failed to read file".to_string())
                    .with_color(Color::Red),
            )
            .finish(),
        );
        (reports, sources_map.clone())
    })?;
    sources_map.insert(err_fn.to_string(), Source::from(source.clone()));

    if verbose {
        println!(
            "{} {}Lexing & Parsing Main Code",
            style("[1/3]").bold().dim(),
            LEXICAL
        );
    }

    let (ast, new_type_store) = parse(err_fn, &source, type_store).map_err(|err: Located<SyntaxError>| {
        let mut reports = Vec::new();
        reports.push(err.to_diagnostic_report());
        (reports, sources_map.clone())
    })?;
    type_store = new_type_store;
    combined_ast.extend(ast);

    if verbose {
        println!(
            "{} {}Running Semantic Analysis & Transformations",
            style("[2/3]").bold().dim(),
            SEMANTIC
        );
    }

    type_store = semantic_processing(&mut combined_ast, errors::FileId::new(err_fn), type_store, analyze_only).map_err(|errs| {
        let reports = errs
            .into_iter()
            .map(|err| err.to_diagnostic_report())
            .collect::<Vec<_>>();
        (reports, sources_map.clone())
    })?;

    if analyze_only {
        return Ok(None);
    }

    if parse_only {
        for stmt in combined_ast {
            println!("{}", stmt);
        }
        return Ok(None);
    }

    if verbose {
        println!("{} {}Compiling", style("[3/3]").bold().dim(), COMPILING);
    }

    compile_ir(&mut combined_ast, errors::FileId::new(err_fn), type_store).map_err(|errs| {
        let reports = errs
            .into_iter()
            .map(|err| {
                err.to_diagnostic_report()
            })
            .collect::<Vec<_>>();
        (reports, sources_map.clone())
    })?;

    let mut compiler = Compiler::new(opt_level, verbose, errors::FileId::new(err_fn));
    compiler.compile(combined_ast).map_err(|err| {
        let mut reports = Vec::new();
        reports.push(err.to_diagnostic_report());
        (reports, sources_map.clone())
    })?;

    Ok(Some(compiler))
}

fn package_file(compiler: Compiler, output_path: &Path, verbose: bool) -> std::io::Result<Output> {
    if compiler.verbose {
        println!("\n{} {}Packaging", style("[1/2]").bold().dim(), PACKAGING);
    }

    let compiled_file = output_path.with_extension("o");
    fs::write(&compiled_file, compiler.output().expect("Output failed"))?;

    if verbose {
        println!(
            "{} {}Creating Executable",
            style("[2/2]").bold().dim(),
            LINKING
        );
    }

    let mut command = if cfg!(not(target_os = "windows")) {
        let mut cmd = Command::new("gcc");
        cmd.args([
            "-no-pie",
            "-o",
            output_path.to_str().unwrap(),
            compiled_file.to_str().unwrap(),
        ]);
        cmd
    } else {
        let mut cmd = Command::new("link");
        cmd.arg(compiled_file.to_str().unwrap()).args([
            "/subsystem:console",
            &format!("/out:{}", output_path.to_str().unwrap()),
            "kernel32.lib",
            "legacy_stdio_definitions.lib",
            "msvcrt.lib",
        ]);
        cmd
    };

    C_IMPORTS.lock().unwrap().iter().for_each(|p| {
        command.arg(p.to_str().unwrap());
    });

    let output = command.output()?;

    if output.status.success() {
        fs::remove_file(compiled_file)?;
        if verbose {
            println!("\n{} Output Executable {}", FILE_OUT, output_path.display());
        }
    }

    Ok(output)
}

fn output_errs(
    sources_map: HashMap<String, Source<String>>,
    reports: Vec<Report<'static, errors::SimpleSpan>>,
) {
    let mut cache = SourceCache {
        sources: &sources_map,
    };

    for report in reports {
        report.eprint(&mut cache).unwrap();
    }
}

fn main() {
    let args = Args::parse();

    let started = Instant::now();

    {
        let mut c_imports = C_IMPORTS.lock().unwrap();
        c_imports.extend(args.include_paths);
    }

    let output_path = args.output.unwrap_or_else(|| {
        args.input.with_extension(if cfg!(target_os = "windows") {
            "exe"
        } else {
            ""
        })
    });

    if args.verbose {
        println!("Input file: {}", args.input.display());
        println!("Output file: {}", output_path.display());
        println!("Optimization level: {}", args.emit_ir);
    }

    match compile_file(&args.input, &args.opt_level, args.verbose, args.parse_only, args.analyze_only) {
        Ok(Some(compiler)) => {
            if args.emit_ir {
                // Emit IR
                let output_ir = compiler.emit_ir();
                let output_file = output_path.with_extension("ll");
                std::fs::write(output_file, output_ir).expect("Failed to write IR");
            }

            match package_file(compiler, &output_path, args.verbose) {
                Ok(output) => {
                    if !output.status.success() {
                        eprintln!(
                            "Compilation failed: {}",
                            String::from_utf8_lossy(&output.stderr)
                        );
                    }
                }
                Err(e) => eprintln!("Error during packaging: {}", e),
            }
        }
        Err((errs, sources_map)) => output_errs(sources_map, errs),
        _ => {}
    };

    println!(
        "{} Done in {}",
        FINISHED,
        style(HumanDuration(started.elapsed())).bold()
    );
}
