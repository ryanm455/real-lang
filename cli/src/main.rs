mod test_runner;

use clap::Parser;
use codegen::compiler::Compiler;
use console::{Emoji, style};
use indicatif::HumanDuration;

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::Instant,
};

#[derive(Parser, Debug)]
#[clap(about, version, author, bin_name = "real-lang")]
struct Args {
    // Input file to compile
    #[clap(value_parser)]
    input: Option<PathBuf>,

    /// Build a local package from a Real manifest instead of a single source.
    #[clap(long, value_parser)]
    manifest_path: Option<PathBuf>,

    /// Require the existing lock file to match, without rewriting it.
    #[clap(long)]
    locked: bool,

    /// Generate public API Markdown, without building or updating the lock file.
    #[clap(long)]
    emit_docs: bool,

    #[clap(subcommand)]
    command: Option<CommandMode>,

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

#[derive(clap::Subcommand, Debug)]
enum CommandMode {
    /// Discover, compile and execute native Real tests.
    Test(test_runner::Options),
}

static PACKAGING: Emoji<'_, '_> = Emoji("🚚  ", "");
static FINISHED: Emoji<'_, '_> = Emoji("✨ ", ":)");
static FILE_OUT: Emoji<'_, '_> = Emoji("📄 ", "->");
static LINKING: Emoji<'_, '_> = Emoji("🔗 ", "");

fn package_file(
    compiler: Compiler,
    output_path: &Path,
    includes: &[PathBuf],
    verbose: bool,
) -> std::io::Result<Output> {
    if compiler.verbose {
        println!("\n{} {}Packaging", style("[1/2]").bold().dim(), PACKAGING);
    }

    let compiled_file = output_path.with_extension("o");
    let object = compiler
        .output()
        .map_err(|error| std::io::Error::other(error.value))?;
    fs::write(&compiled_file, object)?;

    if verbose {
        println!(
            "{} {}Creating Executable",
            style("[2/2]").bold().dim(),
            LINKING
        );
    }

    let mut command = if cfg!(not(target_os = "windows")) {
        let mut cmd = Command::new("gcc");
        cmd.args(["-no-pie", "-o"])
            .arg(output_path)
            .arg(&compiled_file);
        cmd
    } else {
        let mut cmd = Command::new("link");
        let mut output_arg = std::ffi::OsString::from("/out:");
        output_arg.push(output_path);
        cmd.arg(&compiled_file)
            .arg("/subsystem:console")
            .arg(output_arg)
            .args(["kernel32.lib", "legacy_stdio_definitions.lib", "msvcrt.lib"]);
        cmd
    };

    command.args(includes);
    if cfg!(not(target_os = "windows")) {
        // Cranelift can lower rounding to libm calls on baseline CPUs.
        command.arg("-lm");
    }
    let output = command.output()?;

    if output.status.success() {
        fs::remove_file(compiled_file)?;
        if verbose {
            println!("\n{} Output Executable {}", FILE_OUT, output_path.display());
        }
    }

    Ok(output)
}

fn main() {
    let args = Args::parse();

    if let Some(CommandMode::Test(options)) = args.command {
        if args.emit_docs {
            eprintln!("--emit-docs cannot be combined with the test subcommand");
            std::process::exit(2);
        }
        match test_runner::run(options) {
            Ok(true) => return,
            Ok(false) => std::process::exit(1),
            Err(error) => {
                eprintln!("Could not run Real tests: {error}");
                std::process::exit(1);
            }
        }
    }

    let started = Instant::now();

    let project = match (&args.input, &args.manifest_path) {
        (None, Some(path)) => Some(
            cli::packages::open(path, args.locked).unwrap_or_else(|err| {
                eprintln!("Package error: {err}");
                std::process::exit(1);
            }),
        ),
        (Some(_), None) if !args.locked => None,
        _ => {
            eprintln!("Specify one entry file or --manifest-path; --locked requires a manifest");
            std::process::exit(2);
        }
    };
    let input = project
        .as_ref()
        .map(|project| &project.entry)
        .or(args.input.as_ref())
        .unwrap();
    if args.emit_docs {
        if args.emit_ir || args.parse_only || args.analyze_only {
            eprintln!(
                "--emit-docs cannot be combined with --emit-ir, --parse-only or --analyze-only"
            );
            std::process::exit(2);
        }
        let documentation =
            cli::generate_api_docs(input, project.as_ref()).unwrap_or_else(|diagnostics| {
                eprint!("{}", cli::diagnostics(diagnostics));
                std::process::exit(1);
            });
        if let Some(path) = &args.output {
            if let Err(error) = fs::write(path, documentation) {
                eprintln!("Cannot write API documentation {}: {error}", path.display());
                std::process::exit(1);
            }
        } else {
            print!("{documentation}");
        }
        return;
    }
    let output_path = args.output.unwrap_or_else(|| {
        input.with_extension(if cfg!(target_os = "windows") {
            "exe"
        } else {
            ""
        })
    });

    if args.verbose {
        println!("Input file: {}", input.display());
        println!("Output file: {}", output_path.display());
        println!("Optimization level: {}", args.opt_level);
    }

    let result = if let Some(project) = &project {
        cli::compile_project_file(
            input,
            project,
            &args.opt_level,
            args.verbose,
            args.parse_only,
            args.analyze_only,
        )
    } else {
        cli::compile_file(
            input,
            &args.opt_level,
            args.verbose,
            args.parse_only,
            args.analyze_only,
        )
    };
    match result {
        Ok(Some(compiler)) => {
            if args.emit_ir {
                // Emit IR
                let output_ir = compiler.emit_ir();
                let output_file = output_path.with_extension("ll");
                if let Err(error) = fs::write(&output_file, output_ir) {
                    eprintln!("Cannot write IR to {}: {error}", output_file.display());
                    std::process::exit(1);
                }
            }

            match package_file(compiler, &output_path, &args.include_paths, args.verbose) {
                Ok(output) => {
                    if !output.status.success() {
                        eprintln!(
                            "Compilation failed: {}",
                            String::from_utf8_lossy(&output.stderr)
                        );
                        std::process::exit(1);
                    }
                    if let Some(project) = &project
                        && let Err(err) = project.write_lock()
                    {
                        eprintln!("Package error: {err}");
                        std::process::exit(1);
                    }
                }
                Err(e) => {
                    eprintln!("Error during packaging: {}", e);
                    std::process::exit(1);
                }
            }
        }
        Err((errs, sources_map)) => {
            eprint!("{}", cli::diagnostics((errs, sources_map)));
            std::process::exit(1);
        }
        _ => {}
    };

    println!(
        "{} Done in {}",
        FINISHED,
        style(HumanDuration(started.elapsed())).bold()
    );
}
