mod common;

use common::{project, run_cli};
use serde_json::{Value, json};
use std::process::{Command, Output};

fn diagnostic_output(output: &Output) -> Value {
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    serde_json::from_slice(&output.stderr).expect("one JSON envelope on stderr")
}

#[test]
fn check_success_is_silent_and_does_not_link_or_write() {
    let (dir, _) = project(&[("main.rl", "print(2 + 5);")]);
    for format in ["human", "json"] {
        let output = Command::new(env!("CARGO_BIN_EXE_cli"))
            .current_dir(dir.path())
            .env("CC", "there-is-no-compiler-by-this-name")
            .args(["--check", "--format", format, "main.rl"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(
            output.stdout.is_empty() && output.stderr.is_empty(),
            "{output:?}"
        );
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}

#[test]
fn reports_deterministic_json_with_utf8_byte_ranges_and_a_small_syntax_error() {
    let source = "let accent = \"Zoë\";\nprint(accent)\nprint(accent);\n";
    let (dir, _) = project(&[("main.rl", source)]);
    let run = || run_cli(dir.path(), &["--check", "--format", "json", "main.rl"]);
    let output = run();
    let report = diagnostic_output(&output);
    assert_eq!(report["version"], 1);
    let entries = report["diagnostics"].as_array().unwrap();
    assert_eq!(entries.len(), 1);
    let diagnostic = &entries[0];
    let start = source.rfind("print").unwrap();
    assert_eq!(
        diagnostic["range"],
        json!({"start": start, "end": start + 5})
    );
    assert_eq!(diagnostic["code"], "syntax");
    let path = diagnostic["path"].as_str().unwrap();
    assert!(std::path::Path::new(path).ends_with("main.rl"), "{path}");
    let message = diagnostic["message"].as_str().unwrap();
    assert!(
        message.contains("Unexpected token \"print\"") && message.contains("\";\""),
        "{message}"
    );
    assert!(
        !message.contains("Symbol") && message.len() < 150,
        "{message}"
    );
    assert_eq!(diagnostic["notes"], json!([]));
    assert_eq!(run().stderr, output.stderr);
}

#[test]
fn reports_semantic_and_import_errors_without_legacy_ast_output() {
    let (dir, _) = project(&[
        ("main.rl", "import {answer} from answers; print(answer());"),
        ("answers.rl", "pub fn answer() -> Int { ret missing; }"),
    ]);
    let args = ["--check", "--format", "json", "main.rl"];
    let value = diagnostic_output(&run_cli(dir.path(), &args));
    let error = &value["diagnostics"][0];
    assert_eq!(error["code"], "semantic");
    assert!(error["path"].as_str().unwrap().ends_with("answers.rl"));
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("Undeclared variable: missing")
    );

    std::fs::remove_file(dir.path().join("answers.rl")).unwrap();
    let value = diagnostic_output(&run_cli(dir.path(), &args));
    assert_eq!(value["diagnostics"][0]["code"], "import");

    let human = run_cli(dir.path(), &["--check", "main.rl"]);
    assert_eq!(human.status.code(), Some(1));
    assert!(human.stdout.is_empty());
    assert!(String::from_utf8_lossy(&human.stderr).contains("Cannot find module answers"));
}

#[test]
fn manifest_check_does_not_create_or_rewrite_the_lock() {
    let (dir, _) = project(&[
        (
            "real.json",
            r#"{"format":1,"name":"app","version":"1.0.0","entry":"main.rl"}"#,
        ),
        ("main.rl", "print(1);"),
    ]);
    let args = [
        "--check",
        "--format",
        "json",
        "--manifest-path",
        "real.json",
    ];
    let valid = run_cli(dir.path(), &args);
    assert!(valid.status.success(), "{valid:?}");
    assert!(valid.stdout.is_empty() && valid.stderr.is_empty());
    let lock = dir.path().join("real.lock");
    assert!(!lock.exists());
    std::fs::write(&lock, "old lock").unwrap();
    let valid = run_cli(dir.path(), &args);
    assert!(valid.status.success(), "{valid:?}");
    assert_eq!(std::fs::read_to_string(&lock).unwrap(), "old lock");

    let mut locked = args.to_vec();
    locked.push("--locked");
    let value = diagnostic_output(&run_cli(dir.path(), &locked));
    let error = &value["diagnostics"][0];
    assert_eq!(error["code"], "package");
    assert_eq!(error["range"], Value::Null);
    assert_eq!(std::fs::read_to_string(&lock).unwrap(), "old lock");
}

#[test]
fn check_rejects_conflicting_modes_and_json_without_a_check() {
    let (dir, _) = project(&[("main.rl", "print(1);")]);
    for args in [
        &["--check", "--analyze-only", "main.rl"][..],
        &["--check", "--emit-mir", "main.rl"],
        &["--check", "--verbose", "main.rl"],
        &["--check", "test"],
        &["--format", "json", "main.rl"],
    ] {
        let output = run_cli(dir.path(), args);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
    }
}

#[test]
fn ownership_error_includes_the_move_site() {
    let source = "struct Resource: Drop { let id: Int; fn drop(self: Self) {} }\n\
fn demo() { let x = new Resource { id: 1 }; let y = x; print(x.id); }";
    let (dir, _) = project(&[("main.rl", source)]);
    let result = diagnostic_output(&run_cli(
        dir.path(),
        &["--check", "--format", "json", "main.rl"],
    ));
    let error = &result["diagnostics"][0];
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("Use of moved value")
    );
    assert_eq!(error["notes"][0]["message"], "Ownership moved here");
    let moved = source.find("= x").unwrap() + 2;
    assert_eq!(
        error["notes"][0]["range"],
        json!({"start": moved, "end": moved + 1})
    );
    assert_eq!(error["notes"][0]["path"], error["path"]);
}
