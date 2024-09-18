#[macro_use]
extern crate lazy_static;

use ariadne::{sources, Color, Fmt, Label, Report, ReportKind};
use chumsky::{error::SimpleReason, prelude::Simple};
use clap::Parser;
use codegen::Compiler;
use console::{style, Emoji};
use indicatif::HumanDuration;
use ir::IrCompiler;
use std::{
    fs::{read_to_string, File},
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::Mutex,
    time::Instant,
};
use syntax::{lexer, parser, Span};

#[derive(Parser, Debug)]
#[clap(about, version, author, bin_name = "real-lang")]
struct Args {
    input: PathBuf,

    #[clap(short, long)]
    emit_llvm: bool,
}

static LEXICAL: Emoji<'_, '_> = Emoji("🔍  ", "");
static PARSING: Emoji<'_, '_> = Emoji("🤖  ", "");
static SEMANTIC: Emoji<'_, '_> = Emoji("🧠  ", "");
static IR: Emoji<'_, '_> = Emoji("🧱  ", "");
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
    file_name: PathBuf,
    import_file_name: Option<(PathBuf, Span)>,
) -> Result<Compiler, (PathBuf, Vec<syntax::Error>)> {
    let source = import_file_name
        .clone()
        .and_then(|(f_n, s)| {
            Some(read_to_string(file_name.to_owned()).or(Err((
                f_n,
                vec![Simple::custom(s, "Failed to read file.".to_string())],
            ))))
        })
        .unwrap_or(Ok(
            read_to_string(file_name.to_owned()).expect("Failed to read file")
        ))?;

    println!("\n{} Compiling {}\n", FILE_OUT, file_name.to_str().unwrap());

    println!(
        "{} {}Running Lexical Analysis",
        style("[1/4]").bold().dim(),
        LEXICAL
    );

    let tokens = lexer(&source).or_else(|err| Err((file_name.to_owned(), err)))?;

    println!("{} {}Parsing", style("[2/4]").bold().dim(), PARSING);

    let expressions =
        parser(&tokens, source.chars().count()).or_else(|err| Err((file_name.to_owned(), err)))?;

    println!("{} {}Converting to IR", style("[3/4]").bold().dim(), IR);

    let mut ir = IrCompiler::new();
    ir.compile(&expressions)
        .or_else(|err| Err((file_name.to_owned(), vec![err])))?;

    println!("{:?}", ir);

    println!("{} {}Compiling", style("[4/4]").bold().dim(), COMPILING);

    let mut compiler = Compiler::new(ir);

    if let Err(e) = compiler.compile() {
        panic!("{} There was a problem compiling the IR\n{:?}", ERROR, e);
    }

    Ok(compiler)
}

fn compile_object_file(output_object: &Path, output_file: &str) -> Result<Child, std::io::Error> {
    if cfg!(not(target_os = "windows")) {
        let mut com = Command::new("g++");
        com.args([
            "-no-pie",
            "-o",
            output_file,
            output_object.canonicalize().unwrap().to_str().unwrap(),
        ]);
        for p in C_IMPORTS.lock().unwrap().iter() {
            com.arg(p.to_str().unwrap());
        }
        com.spawn()
    } else {
        let mut com = Command::new("link");
        com.arg(output_object.canonicalize().unwrap().to_str().unwrap());
        for p in C_IMPORTS.lock().unwrap().iter() {
            com.arg(p.to_str().unwrap());
        }
        com.args([
            "/subsystem:console",
            &format!("/out:{}.exe", output_file),
            "kernel32.lib",
            "legacy_stdio_definitions.lib",
            "msvcrt.lib",
        ]);
        com.spawn()
    }
}

fn package_file(compiler: Compiler, output_path: PathBuf) {
    println!("\n{} {}Packaging", style("[1/2]").bold().dim(), PACKAGING);

    let compiled_file = output_path.with_extension("o");
    File::create(&compiled_file)
        .expect("Failed to create file")
        .write_all(
            compiler
                .output()
                .expect("Could not output the code.")
                .as_slice(),
        )
        .expect("Failed to write to file");

    println!(
        "{} {}Creating Executable",
        style("[2/2]").bold().dim(),
        LINKING
    );

    let output_exe = output_path.with_extension(if cfg!(target_os = "windows") {
        "exe"
    } else {
        ""
    });

    let compiler_output =
        compile_object_file(compiled_file.as_path(), output_exe.to_str().unwrap());

    if let Err(e) = compiler_output {
        panic!(
            "{} There was a problem compiling the object file\n{}\nMake sure either gcc or link.exe are added to path.",
            ERROR, e
        );
    }

    let running = compiler_output.unwrap().wait();

    if let Err(e) = running {
        panic!(
            "{} There was a compiler error when compiling the object file\n{}.",
            ERROR, e
        );
    } else {
        // remove_file(compiled_file).expect("Failed to cleanup file");

        println!(
            "\n{} Output Executable {}\n",
            FILE_OUT,
            output_exe.to_str().unwrap()
        );
    };
}

fn output_errs(file_name: String, errs: &Vec<syntax::Error>) {
    let mut report = Report::build(
        ReportKind::Error,
        file_name.as_str(),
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
            read_to_string(file_name).unwrap(),
        )]))
        .unwrap();
}

fn main() {
    let args = Args::parse();

    let started = Instant::now();

    match compile_file(args.input.clone(), None) {
        Ok(comp) => package_file(comp, args.input),
        Err((file_name, errs)) => output_errs(file_name.to_str().unwrap().to_string(), &errs),
    };

    println!(
        "{} Done in {}",
        FINISHED,
        style(HumanDuration(started.elapsed())).bold()
    );
}
