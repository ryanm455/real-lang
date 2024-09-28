#[macro_use]
extern crate lazy_static;

use ariadne::{sources, Color, Fmt, Label, Report, ReportKind};
use chumsky::{error::SimpleReason, prelude::Simple};
use clap::Parser;
use codegen::compiler::Compiler;
use console::{style, Emoji};
use indicatif::HumanDuration;
use semantic::semantic_processing;
use std::{
    fs::{self, read_to_string},
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::Mutex,
    time::Instant,
};
use syntax::{parse, Span};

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

fn compile_file<'a, 'c>(
    file_name: &PathBuf,
    opt_level: &String,
    verbose: bool,
    parse_only: bool,
) -> Result<Option<Compiler>, (PathBuf, Vec<Simple<String>>)> {
    let source = read_to_string(file_name).map_err(|_| {
        (
            file_name.to_path_buf(),
            vec![Simple::custom(
                Span::default(),
                "Failed to read file".to_string(),
            )],
        )
    })?;

    if verbose {
        println!("\n{} Compiling {}\n", FILE_OUT, file_name.to_str().unwrap());
        println!(
            "{} {}Lexing & Parsing Code",
            style("[1/3]").bold().dim(),
            LEXICAL
        );
    }

    let mut ast = parse(&source).map_err(|err| {
        (
            file_name.to_path_buf(),
            vec![Simple::custom(Span::default(), err)],
        )
    })?;

    if verbose {
        println!(
            "{} {}Running Semantic Analysis & Transformations",
            style("[2/3]").bold().dim(),
            SEMANTIC
        );
    }

    semantic_processing(&mut ast).map_err(|err| (file_name.to_path_buf(), err))?;

    if parse_only {
        println!("AST: {:?}", ast);
        return Ok(None);
    }

    if verbose {
        println!("{} {}Compiling", style("[3/3]").bold().dim(), COMPILING);
    }

    let mut compiler = Compiler::new(opt_level, verbose);
    compiler.compile(ast).map_err(|err| {
        (
            file_name.to_path_buf(),
            vec![Simple::custom(Span::default(), format!("{:?}", err))],
        )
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

fn output_errs(file_name: &String, errs: &[Simple<String>]) {
    let mut report = Report::build(
        ReportKind::Error,
        file_name,
        errs.first().unwrap().span().start,
    );
    for e in errs.iter() {
        report = match e.reason() {
            SimpleReason::Unexpected => report
                .with_message(format!(
                    "{}, expected {}",
                    e.found()
                        .and(Some("Unexpected token"))
                        .or(Some("Unexpected EOI"))
                        .unwrap(),
                    e.expected()
                        .peekable()
                        .peek()
                        .and(Some("something else".to_string()))
                        .unwrap_or(
                            e.expected()
                                .map(|exp| exp.clone().unwrap_or("EOI".to_string()))
                                .collect::<Vec<String>>()
                                .join(", ")
                        )
                ))
                .with_label(
                    Label::new((file_name.clone(), e.span()))
                        .with_message(format!(
                            "Unexpected token {}",
                            e.found().unwrap_or(&"EOF".to_string()).fg(Color::Red)
                        ))
                        .with_color(Color::Red),
                ),
            SimpleReason::Unclosed { span, delimiter } => report
                .with_message(format!(
                    "Unclosed delimiter {}",
                    delimiter.fg(Color::Yellow)
                ))
                .with_label(
                    Label::new((file_name.clone(), span.clone()))
                        .with_message(format!(
                            "Unclosed delimiter {}",
                            delimiter.fg(Color::Yellow)
                        ))
                        .with_color(Color::Yellow),
                )
                .with_label(
                    Label::new((file_name.clone(), span.clone()))
                        .with_message(format!(
                            "Must be closed before {}",
                            e.found().unwrap_or(&"EOF".to_string()).fg(Color::Red)
                        ))
                        .with_color(Color::Red),
                ),
            SimpleReason::Custom(msg) => report.with_message(msg).with_label(
                Label::new((file_name.clone(), e.span()))
                    .with_message(msg.fg(Color::Red).to_string())
                    .with_color(Color::Red),
            ),
        };
    }

    report
        .finish()
        .print(sources(vec![(
            file_name.clone(),
            fs::read_to_string(file_name).unwrap(),
        )]))
        .unwrap();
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
        println!("Input file: {:?}", args.input);
        println!("Output file: {:?}", output_path);
        println!("Optimization level: {}", args.opt_level);
        println!("Emit IR: {}", args.emit_ir);
    }

    match compile_file(&args.input,  &args.opt_level, args.verbose, args.parse_only) {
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
        Err((file_name, errs)) => output_errs(&String::from(file_name.to_str().unwrap()), &errs),
        _ => {}
    };

    println!(
        "{} Done in {}",
        FINISHED,
        style(HumanDuration(started.elapsed())).bold()
    );
}
