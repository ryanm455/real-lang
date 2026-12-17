use std::{fs, process::Command};

#[cfg(target_os = "linux")]
pub fn assert_stdout(source: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.rl"), source).unwrap();
    let build = Command::new(env!("CARGO_BIN_EXE_cli"))
        .current_dir(dir.path())
        .args(["main.rl", "-o", "program"])
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(dir.path().join("program")).output().unwrap();
    assert!(run.status.success(), "{run:?}");
    assert_eq!(String::from_utf8(run.stdout).unwrap(), expected);
    assert!(run.stderr.is_empty());
}

pub fn assert_error(source: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.rl"), source).unwrap();
    let run = Command::new(env!("CARGO_BIN_EXE_cli"))
        .current_dir(dir.path())
        .args(["--analyze-only", "main.rl"])
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(1), "{source}: {errors}");
    assert!(errors.contains(expected), "{source}: {errors}");
}
