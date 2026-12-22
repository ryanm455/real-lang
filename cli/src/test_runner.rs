use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use cli::packages::Project;

use crate::package_file;

#[derive(clap::Args, Debug)]
pub(crate) struct Options {
    /// Package directory containing the tests/ tree.
    #[clap(long, value_parser)]
    pub root: Option<PathBuf>,

    /// Use this local package manifest and discover tests beside it.
    #[clap(long, value_parser)]
    pub manifest_path: Option<PathBuf>,

    /// Require an up-to-date lock file, without rewriting it.
    #[clap(long)]
    pub locked: bool,

    /// Run only tests whose package-relative paths contain this text.
    #[clap(long, value_parser)]
    pub filter: Option<String>,
}

#[derive(Debug)]
struct Case {
    name: String,
    source: PathBuf,
}

fn collect(root: &Path, directory: &Path, cases: &mut Vec<Case>) -> io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() {
            collect(root, &path, cases)?;
        } else if kind.is_file()
            && path.extension().is_some_and(|ext| ext == "rl")
            && path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .is_some_and(|stem| stem.starts_with("test_") && stem.len() > 5)
        {
            let relative = path.strip_prefix(root).map_err(io::Error::other)?;
            let name = relative
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/");
            cases.push(Case { name, source: path });
        }
    }
    Ok(())
}

fn discover(root: &Path, filter: Option<&str>) -> io::Result<Vec<Case>> {
    let tests = root.join("tests");
    match fs::symlink_metadata(&tests) {
        Ok(metadata) if metadata.file_type().is_symlink() => return Ok(Vec::new()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
        Ok(_) => {}
    }
    let mut cases = vec![];
    collect(root, &tests, &mut cases)?;
    if let Some(pattern) = filter {
        cases.retain(|case| case.name.contains(pattern));
    }
    cases.sort_unstable_by(|left, right| left.name.cmp(&right.name));
    Ok(cases)
}

fn build(source: &Path, executable: &Path, project: Option<&Project>) -> Result<(), String> {
    let result = match project {
        Some(project) => cli::compile_project_file(source, project, "none", false, false, false),
        None => cli::compile_file(source, "none", false, false, false),
    };
    let compiler = result
        .map_err(cli::diagnostics)?
        .ok_or_else(|| "Compiler did not produce a native program".to_string())?;
    let output = package_file(compiler, executable, &[], false)
        .map_err(|error| format!("Linker could not run: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "Linker exited with {}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}

enum Outcome {
    Passed,
    BuildFailed(String),
    RunFailed(Output),
    HarnessFailed(io::Error),
}

fn run_case(
    root: &Path,
    case: &Case,
    build_case: &impl Fn(&Path, &Path) -> Result<(), String>,
) -> Outcome {
    let scratch = match tempfile::Builder::new().prefix("real-test-").tempdir() {
        Ok(directory) => directory,
        Err(error) => return Outcome::HarnessFailed(error),
    };
    let executable = scratch
        .path()
        .join(if cfg!(windows) { "test.exe" } else { "test" });
    if let Err(error) = build_case(&case.source, &executable) {
        return Outcome::BuildFailed(error);
    }
    match Command::new(executable)
        .current_dir(root)
        .stdin(Stdio::null())
        .output()
    {
        Ok(output) if output.status.success() => Outcome::Passed,
        Ok(output) => Outcome::RunFailed(output),
        Err(error) => Outcome::HarnessFailed(error),
    }
}

fn package_context(options: &Options) -> Result<(PathBuf, Option<Project>), String> {
    if options.root.is_some() && options.manifest_path.is_some() {
        return Err("Specify either --root or --manifest-path, not both".to_string());
    }
    if let Some(manifest) = &options.manifest_path {
        let manifest = manifest
            .canonicalize()
            .map_err(|error| format!("{}: {error}", manifest.display()))?;
        let root = manifest
            .parent()
            .ok_or_else(|| "Package manifest has no parent directory".to_string())?;
        let project = cli::packages::open(&manifest, options.locked)?;
        return Ok((root.to_path_buf(), Some(project)));
    }
    let root = options.root.as_deref().unwrap_or(Path::new("."));
    let root = root
        .canonicalize()
        .map_err(|error| format!("{}: {error}", root.display()))?;
    let manifest = root.join("real.json");
    let project = match fs::metadata(&manifest) {
        Ok(_) => Some(cli::packages::open(&manifest, options.locked)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if options.locked {
                return Err("--locked requires a package manifest".to_string());
            }
            None
        }
        Err(error) => return Err(format!("{}: {error}", manifest.display())),
    };
    Ok((root, project))
}

pub(crate) fn run(options: Options) -> Result<bool, String> {
    let (root, project) = package_context(&options)?;
    let cases = discover(&root, options.filter.as_deref())
        .map_err(|error| format!("{}: {error}", root.display()))?;
    let build_case = |source: &Path, executable: &Path| build(source, executable, project.as_ref());
    if cases.is_empty() {
        println!("0 tests matched");
        return Ok(true);
    }
    let mut passed = 0;
    for case in &cases {
        let name = &case.name;
        match run_case(&root, case, &build_case) {
            Outcome::Passed => {
                println!("ok {name}");
                passed += 1;
            }
            Outcome::BuildFailed(error) => {
                println!("FAILED {name} (build)");
                eprintln!("{name}: {error}");
            }
            Outcome::RunFailed(output) => {
                println!("FAILED {name} (run)");
                eprintln!("{name}: exited with {}", output.status);
                if !output.stdout.is_empty() {
                    eprintln!("stdout:\n{}", String::from_utf8_lossy(&output.stdout));
                }
                if !output.stderr.is_empty() {
                    eprintln!("stderr:\n{}", String::from_utf8_lossy(&output.stderr));
                }
            }
            Outcome::HarnessFailed(error) => {
                println!("FAILED {name} (runner)");
                eprintln!("{name}: {error}");
            }
        }
    }
    let failed = cases.len() - passed;
    println!("{passed} passed, {failed} failed");
    Ok(failed == 0)
}
