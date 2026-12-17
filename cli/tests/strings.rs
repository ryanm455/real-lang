use std::{fs, process::Command};

#[cfg(target_os = "linux")]
fn assert_stdout(source: &str, expected: &str) {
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

#[test]
#[cfg(target_os = "linux")]
fn strings_and_interpolation_print_exact_utf8_without_a_fixture() {
    assert_stdout(
        concat!(
            include_str!("../../examples/greeting.rl"),
            include_str!("fixtures/strings.rl")
        ),
        concat!(
            "Hello, Zoë (29)!\n\nπ😀\n-42\ntrue\n李 (43)\na\0b\n",
            "literal \\(x) and \"quote\"\t\nend\nnested x9false\n",
            "13 bytes, 6 scalars\n65\n233\n8364\n128512\n101\n769\n195\n",
            "true\ntrue\nname\nname!\n"
        ),
    );
}

#[test]
#[cfg(target_os = "linux")]
fn temporary_arguments_live_through_the_call_and_drop_in_reverse_order() {
    assert_stdout(
        include_str!("fixtures/temporaries.rl"),
        "make first\nmake second\ndrop second\ndrop first\nfirst and second\n0\n1\n2\n",
    );
}

#[test]
fn interpolation_preserves_diagnostics_and_builtin_privacy() {
    for (source, expected) in [
        (
            r#"struct Plain {} let p = new Plain {}; print("\(p)");"#,
            "Describable",
        ),
        (r#"fn f<T>(x: T) { print("\(x)"); }"#, "Describable"),
        (
            r#"print("\(Builtin.write_byte(65))");"#,
            "Builtin is private",
        ),
        (r#"print("\()");"#, "Unexpected token"),
        (r#"print("\q");"#, "Invalid token"),
        (r#"print("\(1");"#, "Invalid token"),
        (r#"let x = ["hello"][0];"#, "before borrowing"),
    ] {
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
}
