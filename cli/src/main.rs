#[macro_use]
extern crate lazy_static;

use ariadne::{sources, Color, Fmt, Label, Report, ReportKind};
use chumsky::{error::SimpleReason, prelude::Simple};
use clap::Parser;
use codegen::Compiler;
use console::{style, Emoji};
use dashmap::DashMap;
use indicatif::HumanDuration;
use inkwell::{
    builder::Builder,
    context::Context,
    module::Module,
    passes::PassManager,
    targets::{CodeModel, FileType, InitializationConfig, RelocMode, Target, TargetMachine},
    types::BasicType,
    values::FunctionValue,
    AddressSpace, OptimizationLevel,
};
use std::{
    env::temp_dir,
    fs::{read_to_string, remove_file},
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::Mutex,
    time::Instant,
};
use syntax::{lexer, parser, Span, TopLevelExpr};

#[derive(Parser, Debug)]
#[clap(about, version, author, bin_name = "real-lang")]
struct Args {
    input: PathBuf,

    #[clap(short, long)]
    emit_llvm: bool,
}

static LEXICAL: Emoji<'_, '_> = Emoji("🔍  ", "");
static PARSING: Emoji<'_, '_> = Emoji("🤖  ", "");
static PACKAGING: Emoji<'_, '_> = Emoji("🚚  ", "");
static COMPILING: Emoji<'_, '_> = Emoji("📦  ", "");
static FINISHED: Emoji<'_, '_> = Emoji("✨ ", ":)");
static FILE_OUT: Emoji<'_, '_> = Emoji("📄 ", "->");
static LINKING: Emoji<'_, '_> = Emoji("🔗 ", "");
static ERROR: Emoji<'_, '_> = Emoji("❌ ", "!");

lazy_static! {
    static ref IMPORTED_MODULES: DashMap<String, codegen::Module> = DashMap::new();
    static ref C_IMPORTS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
}

fn compile_file<'a, 'c>(
    context: &'c Context,
    module: &'a Module<'c>,
    builder: &'a Builder<'c>,
    fpm: &'a PassManager<FunctionValue<'c>>,
    file_name: PathBuf,
    import_file_name: Option<(PathBuf, Span)>,
) -> Result<codegen::Module, (PathBuf, Vec<syntax::Error>)> {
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
        style("[1/3]").bold().dim(),
        LEXICAL
    );

    let tokens = lexer(&source).or_else(|err| Err((file_name.to_owned(), err)))?;

    println!("{} {}Parsing", style("[2/3]").bold().dim(), PARSING);

    let expressions =
        parser(&tokens, source.chars().count()).or_else(|err| Err((file_name.to_owned(), err)))?;

    println!("{} {}Compiling", style("[3/3]").bold().dim(), COMPILING);

    let mut compiler = Compiler::new(context, module, builder, fpm);

    for (expr, span) in expressions {
        match expr {
            TopLevelExpr::Import((import_fn, span), r#as) => {
                let import_fn = PathBuf::from(import_fn).canonicalize().unwrap();

                if let Some(r#as) = r#as {
                    let module = IMPORTED_MODULES
                        .get(import_fn.to_str().unwrap())
                        .and_then(|m| Some(Ok(m.to_owned())))
                        .unwrap_or_else(|| {
                            compile_file(
                                context,
                                module,
                                builder,
                                fpm,
                                import_fn,
                                Some((file_name.to_owned(), span)),
                            )
                        })?;

                    compiler.module_store.add_module(r#as, module);
                } else if !C_IMPORTS.lock().unwrap().contains(&import_fn) {
                    C_IMPORTS.lock().unwrap().push(import_fn);
                }
            }
            _ => {
                compiler
                    .compile(&expr, &span, false, import_file_name.is_none())
                    .or_else(|e| {
                        Err((file_name.to_owned(), vec![Simple::custom(e.span, e.msg)]))
                    })?;
            }
        }
    }

    Ok(compiler.module_store.get_exports().clone())
}

fn compile_builtin_fn<'a, 'c>(context: &'c Context, module: &'a Module<'c>) {
    // more builtin / c functions can be added here
    let param = context.i8_type().ptr_type(AddressSpace::Generic);
    module.add_function(
        "printf",
        context
            .void_type()
            .fn_type(&[param.as_basic_type_enum().into()], true),
        None,
    );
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

fn package_file(module: &Module, output_path: PathBuf, emit_llvm: bool) {
    println!("\n{} {}Packaging", style("[1/2]").bold().dim(), PACKAGING);

    Target::initialize_x86(&InitializationConfig::default());

    let target_triple = TargetMachine::get_default_triple();
    let target = Target::from_triple(&target_triple).unwrap();
    let target_machine = target
        .create_target_machine(
            &target_triple,
            "x86-64",
            "+avx2",
            OptimizationLevel::Default,
            RelocMode::Default,
            CodeModel::Default,
        )
        .unwrap();

    let mut object_file_loc: PathBuf = temp_dir();
    object_file_loc.push("tmp_object.o");

    target_machine
        .write_to_file(module, FileType::Object, object_file_loc.as_path())
        .unwrap();

    if emit_llvm {
        let ir_file = output_path.with_extension("ll");
        module.print_to_file(&ir_file).unwrap();
        println!("\n{} IR code {}\n", FILE_OUT, ir_file.to_str().unwrap());
    }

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
        compile_object_file(object_file_loc.as_path(), output_exe.to_str().unwrap());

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
        remove_file(object_file_loc).expect("Failed to cleanup file");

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

    let context = Context::create();
    let module = context.create_module(args.input.to_str().unwrap());
    let builder = context.create_builder();

    let fpm = PassManager::create(&module);

    fpm.add_instruction_combining_pass();
    fpm.add_reassociate_pass();
    fpm.add_gvn_pass();
    fpm.add_cfg_simplification_pass();
    fpm.add_basic_alias_analysis_pass();
    fpm.add_promote_memory_to_register_pass();
    fpm.add_instruction_combining_pass();
    fpm.add_reassociate_pass();

    fpm.initialize();

    let started = Instant::now();

    compile_builtin_fn(&context, &module);

    match compile_file(&context, &module, &builder, &fpm, args.input.clone(), None) {
        Ok(_) => package_file(&module, args.input, args.emit_llvm),
        Err((file_name, errs)) => output_errs(file_name.to_str().unwrap().to_string(), &errs),
    };

    println!(
        "{} Done in {}",
        FINISHED,
        style(HumanDuration(started.elapsed())).bold()
    );
}
