mod test_runner;

use clap::Parser;
use codegen::compiler::Compiler;

use std::{
    env::consts::EXE_EXTENSION,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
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

    /// Check source and ownership without emitting files. Success is silent.
    #[clap(long, conflicts_with_all = &[
        "emit-docs", "emit-ir", "emit-mir", "parse-only", "analyze-only",
        "no-mir-opt", "output", "include-paths", "opt-level", "verbose"
    ])]
    check: bool,

    /// Format check diagnostics (default: human).
    #[clap(long, requires = "check", possible_values = &["human", "json"])]
    format: Option<String>,

    /// Generate public API Markdown, without building or updating the lock file.
    #[clap(long)]
    emit_docs: bool,

    #[clap(subcommand)]
    command: Option<CommandMode>,

    // Emit IR
    #[clap(short, long)]
    emit_ir: bool,

    /// Emit mid-end CFG MIR alongside compilation.
    #[clap(long)]
    emit_mir: bool,

    /// Skip MIR optimization for reference builds. Does not change the backend optimization level.
    #[clap(long, conflicts_with_all = &["emit-docs", "parse-only", "analyze-only"])]
    no_mir_opt: bool,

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

fn package_file(
    compiler: Compiler,
    output_path: &Path,
    includes: &[PathBuf],
) -> Result<(), String> {
    let verbose = compiler.verbose;
    if verbose {
        println!("\n[1/2] Packaging");
    }

    let object = compiler.output().map_err(|error| error.to_string())?;
    let mut compiled_file = tempfile::Builder::new()
        .prefix("real-obj-")
        .suffix(".o")
        .tempfile()
        .map_err(|err| format!("Error during packaging: {err}"))?;
    compiled_file
        .write_all(&object)
        .map_err(|err| format!("Error during packaging: {err}"))?;
    compiled_file
        .flush()
        .map_err(|err| format!("Error during packaging: {err}"))?;

    if verbose {
        println!("[2/2] Creating Executable");
    }

    let mut command = if cfg!(not(target_os = "windows")) {
        let cc = std::env::var_os("CC").unwrap_or_else(|| "cc".into());
        let mut cmd = Command::new(cc);
        if cfg!(target_os = "linux") {
            cmd.arg("-no-pie");
        }
        cmd.arg("-o").arg(output_path).arg(compiled_file.path());
        cmd
    } else {
        let mut cmd = Command::new("link");
        let mut output_arg = std::ffi::OsString::from("/out:");
        output_arg.push(output_path);
        cmd.arg(compiled_file.path())
            .arg("/subsystem:console")
            .arg(output_arg)
            .args(["kernel32.lib", "legacy_stdio_definitions.lib", "msvcrt.lib"]);
        cmd
    };

    command.args(includes);
    if cfg!(target_os = "linux") {
        // Cranelift can lower rounding to libm calls on baseline CPUs.
        command.arg("-lm");
    }
    let output = command
        .output()
        .map_err(|err| format!("Linker could not run: {err}"))?;

    if !output.status.success() {
        return Err(format!(
            "Compilation failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    if verbose {
        println!("\nOutput Executable {}", output_path.display());
    }
    Ok(())
}

fn run(args: Args) -> Result<(), (i32, String)> {
    if let Some(CommandMode::Test(options)) = args.command {
        if args.check {
            return Err((
                2,
                "--check cannot be combined with the test subcommand".into(),
            ));
        }
        if args.no_mir_opt {
            return Err((
                2,
                "--no-mir-opt cannot be combined with the test subcommand".into(),
            ));
        }
        if args.emit_docs {
            return Err((
                2,
                "--emit-docs cannot be combined with the test subcommand".into(),
            ));
        }
        return match test_runner::run(options) {
            Ok(true) => Ok(()),
            Ok(false) => Err((1, String::new())),
            Err(error) => Err((1, format!("Could not run Real tests: {error}"))),
        };
    }

    let started = Instant::now();
    let json_check = args.format.as_deref() == Some("json");
    let project = match (&args.input, &args.manifest_path) {
        (None, Some(path)) => Some(cli::packages::open(path, args.locked).map_err(|err| {
            let message = if json_check {
                cli::package_json(path, &err)
            } else {
                format!("Package error: {err}")
            };
            (1, message)
        })?),
        (Some(_), None) if !args.locked => None,
        _ => {
            return Err((
                2,
                "Specify one entry file or --manifest-path; --locked requires a manifest".into(),
            ));
        }
    };
    let input = project
        .as_ref()
        .map(|project| &project.entry)
        .or(args.input.as_ref())
        .unwrap();

    if args.check {
        return cli::check(input, project.as_ref())
            .map_err(|diagnostics| (1, diagnostics.render_check(json_check)));
    }

    if args.emit_docs {
        if args.emit_ir || args.emit_mir || args.parse_only || args.analyze_only {
            return Err((
                2,
                "--emit-docs cannot be combined with --emit-ir, --emit-mir, --parse-only or --analyze-only"
                    .into(),
            ));
        }
        let documentation = cli::generate_api_docs(input, project.as_ref())
            .map_err(|diagnostics| (1, cli::diagnostics(diagnostics)))?;
        if let Some(path) = &args.output {
            fs::write(path, documentation).map_err(|err| {
                (
                    1,
                    format!("Cannot write API documentation {}: {err}", path.display()),
                )
            })?;
        } else {
            print!("{documentation}");
        }
        return Ok(());
    }

    let mode = match (args.parse_only, args.analyze_only) {
        (true, true) => {
            return Err((
                2,
                "--parse-only and --analyze-only cannot be combined".into(),
            ));
        }
        (true, false) => cli::CompileMode::ParseOnly,
        (false, true) => cli::CompileMode::AnalyzeOnly,
        (false, false) => cli::CompileMode::Build,
    };
    if mode != cli::CompileMode::Build && (args.emit_ir || args.emit_mir) {
        return Err((
            2,
            "--parse-only and --analyze-only cannot be combined with --emit-ir or --emit-mir"
                .into(),
        ));
    }

    let opt_level = cli::OptLevel::parse(&args.opt_level);
    let output_path = args
        .output
        .unwrap_or_else(|| input.with_extension(EXE_EXTENSION));

    if args.verbose {
        println!("Input file: {}", input.display());
        println!("Output file: {}", output_path.display());
        println!("Optimization level: {opt_level}");
        if args.no_mir_opt {
            println!("MIR optimization disabled");
        }
    }

    let compiled = cli::compile(
        input,
        cli::CompileOptions {
            project: project.as_ref(),
            opt_level,
            no_mir_opt: args.no_mir_opt,
            verbose: args.verbose,
            emit_ir: args.emit_ir,
            emit_mir: args.emit_mir,
            mode,
        },
    )
    .map_err(|diagnostics| (1, cli::diagnostics(diagnostics)))?;

    if let Some(compiler) = compiled {
        if args.emit_ir {
            let output_file = output_path.with_extension("ll");
            fs::write(&output_file, compiler.emit_ir()).map_err(|err| {
                (
                    1,
                    format!("Cannot write IR to {}: {err}", output_file.display()),
                )
            })?;
        }
        if let Some(mir) = compiler.emit_mir() {
            let output_file = output_path.with_extension("mir");
            fs::write(&output_file, mir).map_err(|err| {
                (
                    1,
                    format!("Cannot write MIR to {}: {err}", output_file.display()),
                )
            })?;
        }
        package_file(compiler, &output_path, &args.include_paths).map_err(|err| (1, err))?;
        if let Some(project) = &project {
            project
                .write_lock()
                .map_err(|err| (1, format!("Package error: {err}")))?;
        }
    }

    let elapsed = started.elapsed();
    let time = if elapsed.as_secs() >= 60 {
        format!("{}m {}s", elapsed.as_secs() / 60, elapsed.as_secs() % 60)
    } else if elapsed.as_secs() >= 1 {
        format!("{:.2}s", elapsed.as_secs_f64())
    } else {
        format!("{}ms", elapsed.as_millis())
    };
    println!("Done in {time}");
    Ok(())
}

fn main() {
    if let Err((code, message)) = run(Args::parse()) {
        if !message.is_empty() {
            if message.ends_with('\n') {
                eprint!("{message}");
            } else {
                eprintln!("{message}");
            }
        }
        std::process::exit(code);
    }
}
