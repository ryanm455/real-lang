mod common;
use common::*;

#[test]
#[cfg(target_os = "linux")]
fn result_example_handles_success_and_both_recoverable_failures() {
    assert_stdout(
        include_str!("../../examples/result.rl"),
        "listening on 8080\ninvalid port 0\nport missing\n",
    );
}

#[test]
#[cfg(target_os = "linux")]
fn nested_results_transfer_and_drop_only_the_active_payload() {
    assert_stdout(
        include_str!("fixtures/result_moves.rl"),
        "guard 1\nguard 3\nticket 10\nguard 4\n10\nguard 1\nguard 2\ninput error 20\nguard 3\nAPI error 21\nguard 4\n21\n",
    );
}

#[test]
fn validates_result_types_and_exhaustiveness() {
    for (source, error) in [
        (
            "let x: Result<Int, Bool> = Result.ok(42); let y = match x {ok(n) => n};",
            "missing case err",
        ),
        (
            "let x: Result<Int, Bool> = Result.err(false); let y = match x {err(e) => 0};",
            "missing case ok",
        ),
        (
            "let x: Result<Int, Bool> = Result.err(42);",
            "Type mismatch",
        ),
        ("let x = Result.ok(42);", "Cannot infer"),
        (
            "let x: Result<Int, String> = Result.err::<Int, Bool>(false);",
            "Type mismatch",
        ),
    ] {
        assert_error(source, error);
    }
}

#[test]
fn unique_result_payload_cannot_escape_a_borrow() {
    let defs =
        "struct R: Drop {fn drop(self: Self) {}} let x: Result<Int, R> = Result.err(new R {});";
    for (body, error) in [
        (
            "let r = match x {ok(n) => new R {}, err(e) => e};",
            "Cannot move borrowed",
        ),
        (
            "let r = match consuming x {ok(n) => new R {}, err(e) => e}; let y = x;",
            "moved",
        ),
    ] {
        assert_error(&format!("{defs} {body}"), error);
    }
}

#[test]
#[cfg(target_os = "linux")]
fn runtime_traps_do_not_become_result_errors() {
    use std::{fs, os::unix::process::ExitStatusExt, process::Command};

    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.rl"),
        r#"
fn unsafeFirst(items: Array<Int>) -> Result<Int, String> {
    ret Result.ok(items[0]);
}
let empty: Array<Int> = [];
print(match unsafeFirst(empty) {ok(n) => "value", err(e) => "recovered"});
"#,
    )
    .unwrap();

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

    let run = Command::new(dir.path().join("program"))
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(matches!(run.status.signal(), Some(4 | 5)), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
}
