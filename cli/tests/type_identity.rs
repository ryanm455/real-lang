use std::{fs, path::Path, process::Command};

fn analyze(source: &str, ok: bool) -> String {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("types.rl");
    fs::write(&input, source).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_cli"))
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap())
        .arg("--analyze-only")
        .arg(input)
        .output()
        .unwrap();
    let errors = String::from_utf8(result.stderr).unwrap();
    assert_eq!(
        result.status.code(),
        Some(if ok { 0 } else { 1 }),
        "{errors}"
    );
    errors
}

#[test]
fn nested_tuple_annotations_agree_across_calls() {
    analyze(
        r#"
        fn take(arg: (Int, (Bool, Int))) {}
        let a: (Int, (Bool, Int)) = (1, (true, 2));
        let b: (Int, (Bool, Int)) = a;
        take(b);
    "#,
        true,
    );
}

#[test]
fn tuple_arguments_reuse_the_same_specialization() {
    analyze(
        r#"
        struct Box<T> { let value: T; }
        let a: Box<(Int, Bool)> = new Box::<(Int, Bool)> { value: (1, true) };
        let b: Box<(Int, Bool)> = a;
        let c: (Int, Bool) = b.value;
    "#,
        true,
    );
}

#[test]
fn tuple_length_must_match_in_both_directions() {
    for value in ["(1,)", "(1, true, 2)"] {
        let errors = analyze(&format!("let x: (Int, Bool) = {value};"), false);
        assert!(errors.contains("Type mismatch"), "{errors}");
    }
}

#[test]
fn tuple_order_matters_and_diagnostics_show_type_names() {
    let errors = analyze(
        "let a: (Int, Bool) = (1, true); let b: (Bool, Int) = a;",
        false,
    );
    assert!(
        errors.contains("expected (Bool, Int), found (Int, Bool)"),
        "{errors}"
    );
}

#[test]
fn different_tuple_arguments_produce_distinct_specializations() {
    let errors = analyze(
        r#"
        struct Box<T> { let value: T; }
        let a = new Box::<(Bool, Int)> { value: (true, 1) };
        let b: Box<(Int, Bool)> = a;
    "#,
        false,
    );
    assert!(
        errors.contains("Type mismatch") && !errors.contains("TypeId"),
        "{errors}"
    );
}

#[test]
fn inferred_tuple_can_be_passed_before_or_after_function_definition() {
    let function = "fn take(arg: (Int, Bool)) {}";
    let usage = "let pair = (1, true); take(pair);";
    analyze(&format!("{usage} {function}"), true);
    analyze(&format!("{function} {usage}"), true);
}

#[test]
fn forward_call_uses_declared_argument_and_result_types() {
    analyze(
        "let n: Int = add(1); fn add(x: Int) -> Int { ret x + 1; }",
        true,
    );
}
