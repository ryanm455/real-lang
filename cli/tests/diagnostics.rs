use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn analyse(dir: &Path, source: &str) -> Output {
    fs::write(dir.join("main.rl"), source).unwrap();
    Command::new(env!("CARGO_BIN_EXE_cli"))
        .current_dir(dir)
        .args(["--analyze-only", "main.rl"])
        .output()
        .unwrap()
}

#[test]
fn diagnostics_use_character_columns_after_multibyte_text() {
    let dir = tempfile::tempdir().unwrap();
    let result = analyse(dir.path(), r#"let accent = "Zoë"; missing;"#);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("Undeclared variable: missing"), "{stderr}");
    assert!(stderr.contains("main.rl:1:21"), "{stderr}");
}

#[test]
fn conflicting_scope_declarations_are_local_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    for (source, message, location) in [
        (
            "fn outer() {\n    struct Taken {}\n    fn Taken() {}\n}",
            "Duplicate declaration of Taken",
            "main.rl:3:5",
        ),
        (
            "fn outer() {\n    struct Taken {}\n    fn Taken();\n}",
            "Redeclaration of variable: Taken",
            "main.rl:2:5",
        ),
        (
            "fn outer() {\n    let Taken = 1;\n    struct Taken {}\n}",
            "Redeclaration of variable: Taken",
            "main.rl:3:5",
        ),
    ] {
        let result = analyse(dir.path(), source);
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.code(), Some(1), "{source}\n{stderr}");
        assert!(
            stderr.contains(message) && stderr.contains(location),
            "{source}\n{stderr}"
        );
    }
}

#[test]
fn seeded_source_mutations_exit_cleanly_or_report_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let mut rejected = 0;
    for seed in [
        r#"let greeting = "Zoë \(40 + 2)"; print(greeting);"#,
        "fn choose(ok: Bool) -> Int { ret if ok { 1 } else { 2 }; }",
        "let values = [1, 2]; for n in values { if n == 1 { continue; } print(n); }",
        "enum Choice { case yes(Int); case no; } let v = Choice.yes(2); let result = match v { yes(n) => n, no => 0 };",
    ] {
        assert!(
            analyse(dir.path(), seed).status.success(),
            "invalid seed: {seed}"
        );
        for (start, ch) in seed.char_indices().step_by(4) {
            let end = start + ch.len_utf8();
            for edit in ["", "\"", ")", "λ"] {
                let mutated = format!("{}{edit}{}", &seed[..start], &seed[end..]);
                let result = analyse(dir.path(), &mutated);
                let stderr = String::from_utf8_lossy(&result.stderr);
                match result.status.code() {
                    Some(0) => assert!(stderr.is_empty(), "{mutated:?}\n{stderr}"),
                    Some(1) => {
                        assert!(stderr.contains("Error:"), "{mutated:?}\n{stderr}");
                        rejected += 1;
                    }
                    unexpected => panic!("{mutated:?} returned {unexpected:?}\n{stderr}"),
                }
            }
        }
    }
    assert!(rejected > 0);
}

#[test]
fn unusable_ir_output_path_reports_a_write_error() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.rl"), "let n = 1;").unwrap();
    fs::create_dir(dir.path().join("output.ll")).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_cli"))
        .current_dir(dir.path())
        .args(["main.rl", "--emit-ir", "-o", "output"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("Cannot write IR to output.ll"), "{stderr}");
}

#[test]
#[cfg(target_os = "linux")]
fn native_linker_accepts_non_utf8_output_paths() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    let dir = tempfile::tempdir().unwrap();
    let out = OsStr::from_bytes(b"program-\xff");
    fs::write(dir.path().join("main.rl"), "print(42);").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_cli"))
        .current_dir(dir.path())
        .args(["main.rl", "-o"])
        .arg(out)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let result = Command::new(dir.path().join(out)).output().unwrap();
    assert!(result.status.success());
    assert_eq!(result.stdout, b"42\n");
}
