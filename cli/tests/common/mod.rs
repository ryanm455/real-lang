#![allow(dead_code)]
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

pub fn write_file(dir: &Path, name: &str, contents: &str) {
    let path = dir.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

pub fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    for (name, contents) in files {
        write_file(dir.path(), name, contents);
    }
    let main = dir.path().join("main.rl");
    (dir, main)
}

pub fn run_cli(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cli"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

pub fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty(), "{output:?}");
}

pub fn analyze_source(source: &str) -> Output {
    let (dir, _) = project(&[("main.rl", source)]);
    run_cli(dir.path(), &["--analyze-only", "main.rl"])
}

pub fn assert_analyze_ok(source: &str) {
    let output = analyze_source(source);
    assert_success(&output);
}

pub fn assert_error(source: &str, expected: &str) -> String {
    let output = analyze_source(source);
    let errors = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(output.status.code(), Some(1), "{source}: {errors}");
    assert!(errors.contains(expected), "{source}: {errors}");
    errors
}

pub fn assert_compile_error(source: &str, expected: &str) -> String {
    let (dir, _) = project(&[("main.rl", source)]);
    let output = run_cli(dir.path(), &["main.rl", "-o", "program"]);
    let errors = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(output.status.code(), Some(1), "{source}: {errors}");
    assert!(errors.contains(expected), "{source}: {errors}");
    errors
}

#[cfg(target_os = "linux")]
pub fn fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

#[cfg(target_os = "linux")]
pub fn build_and_run_in(dir: &Path, args: &[&str], exe: &Path) -> Output {
    let build = run_cli(dir, args);
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(exe).current_dir(dir).output().unwrap();
    assert!(run.status.success(), "{run:?}");
    assert!(run.stderr.is_empty(), "{run:?}");
    run
}

#[cfg(target_os = "linux")]
pub fn assert_stdout(source: &str, expected: &str) {
    let (dir, _) = project(&[("main.rl", source)]);
    let run = build_and_run_in(
        dir.path(),
        &["main.rl", "-o", "program"],
        &dir.path().join("program"),
    );
    assert_eq!(String::from_utf8(run.stdout).unwrap(), expected);
}

#[cfg(target_os = "linux")]
pub fn assert_trap(source: &str) {
    use std::os::unix::process::ExitStatusExt;
    let (dir, _) = project(&[("main.rl", source)]);
    let build = run_cli(dir.path(), &["main.rl", "-o", "program"]);
    assert!(
        build.status.success(),
        "{source}: {}",
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(dir.path().join("program"))
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        matches!(run.status.signal(), Some(4 | 5 | 8)),
        "expected a trap for {source}, got {run:?}"
    );
    assert!(run.stdout.is_empty(), "{source} unexpectedly printed");
}

#[cfg(target_os = "linux")]
pub fn assert_allocations(source: &str, expected_stdout: &[u8]) {
    let (dir, _) = project(&[(
        "main.rl",
        &format!("extern fn counts(allocations: Int, releases: Int);\n{source}"),
    )]);
    let fixture = fixture_path("allocations.c");
    let build = Command::new(env!("CARGO_BIN_EXE_cli"))
        .current_dir(dir.path())
        .args(["main.rl", "--include=-Wl,--wrap=malloc,--wrap=free", "-I"])
        .arg(&fixture)
        .args(["-o", "program"])
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(dir.path().join("program"))
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(run.status.success(), "{run:?}");
    assert_eq!(run.stdout, expected_stdout);
}
