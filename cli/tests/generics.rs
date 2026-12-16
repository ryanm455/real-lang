use std::{fs, path::Path, process::Command};

fn compiler() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cli"));
    command.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap());
    command
}

#[test]
fn parse_only_stops_before_type_checking() {
    let input = "cli/tests/fixtures/wrong_arity.rl";
    assert!(
        compiler()
            .args(["--parse-only", input])
            .output()
            .unwrap()
            .status
            .success()
    );
    let result = compiler().args(["--analyze-only", input]).output().unwrap();
    assert_eq!(result.status.code(), Some(1));
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(error.contains("expected 1, found 2"), "{error}");
}

#[test]
fn rejects_mismatched_generic_field() {
    let result = compiler()
        .args(["--analyze-only", "cli/tests/fixtures/wrong_field.rl"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(error.contains("Type mismatch"), "{error}");
}

#[cfg(target_os = "linux")]
#[test]
fn specializes_and_runs_two_box_types() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("boxes.rl");
    let binary = dir.path().join("boxes");
    let source = include_str!("../../examples/box.rl");
    fs::write(
        &input,
        format!(
            "{source}\nextern fn check(sum_arg: Int, enabled_arg: Bool);\ncheck(sum, enabled);"
        ),
    )
    .unwrap();
    let result = compiler()
        .arg(&input)
        .args(["-I", "cli/tests/fixtures/check.c", "-o"])
        .arg(&binary)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(Command::new(binary).status().unwrap().success());
}
