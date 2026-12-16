use std::{fs, path::Path, process::Command};

fn check(source: &str, expected_error: Option<&str>, native: bool) {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("inference.rl");
    let binary = dir.path().join("test");
    fs::write(&input, source).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cli"));
    cmd.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap())
        .arg(input);
    if native {
        cmd.args(["-I", "cli/tests/fixtures/check.c", "-o"])
            .arg(&binary);
    } else {
        cmd.arg("--analyze-only");
    }
    let output = cmd.output().unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    if let Some(message) = expected_error {
        assert_eq!(output.status.code(), Some(1), "{errors}");
        assert!(errors.contains(message), "{errors}");
    } else {
        assert!(output.status.success(), "{errors}");
        if native {
            assert!(Command::new(binary).status().unwrap().success());
        }
    }
}

#[test]
fn checks_returns_including_nested_branches() {
    for source in [
        "fn bad() -> Int { ret true; }",
        "fn bad() -> Int { ret; }",
        "fn bad() { ret 1; }",
        "fn bad(flag: Bool) -> Int { if flag { ret 2; } else { ret false; } }",
        "fn bad() -> (Int, Bool) { ret (true, 2); }",
    ] {
        check(source, Some("Invalid return type"), false);
    }
    check(
        "fn bad(flag: Bool) -> Int { if flag { ret 1; } }",
        Some("Missing return"),
        false,
    );
}

#[test]
fn rejects_wrong_field_and_method_argument_types() {
    let def = "struct S { let n: Int; pub fn f(self: S, b: Bool) -> Int { ret self.n; } }";
    for body in [
        "let s = new S { n: false };",
        "let s = new S { n: 1 }; s.f(2);",
    ] {
        check(&format!("{def} {body}"), Some("Type mismatch"), false);
    }
}

#[test]
#[cfg(target_os = "linux")]
fn operator_result_and_method_receiver() {
    check(
        r#"
extern fn check(n: Int, b: Bool);
struct Count {
    let n: Int;
    pub fn plus(self: Count, amount: Int) -> Int { ret self.n + amount; }
    pub fn ==(self: Count, other: Count) -> Bool { ret true; }
}
let count = new Count { n: 42 };
let equal = count == count;
check(count.plus(1), equal);
"#,
        None,
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn contextual_literals_call_the_declared_initializer() {
    check(
        r#"
extern fn check(n: Int, b: Bool);
struct Offset: ExpressibleByIntegerLiteral {
    let adjusted: Int;
    pub fn init(raw: Builtin.Int64) -> Offset {
        let n = new Int { value: raw };
        ret new Offset { adjusted: n + 1 };
    }
}
struct Box<T> { let item: T; }
fn take(x: Offset) -> Int { ret x.adjusted; }
fn make() -> Offset { ret 42; }
let n = make();
check(n.adjusted, true);
check(take(42), true == true);
let boxed: Box<Offset> = new Box { item: 42 };
check(boxed.item.adjusted, true);
"#,
        None,
        true,
    );
}

#[test]
fn inferred_generic_struct() {
    check(
        "struct Box<T> { let item: T; } let x = new Box { item: 1 }; let y: Box<Int> = x; let n: Int = y.item;",
        None,
        false,
    );
}

#[test]
fn rejects_incompatible_implicit_conversions() {
    for source in [
        "let b: Bool = 1;",
        "let x = true; let y: Int = x;",
        "let n = 1; let b: Bool = n;",
        "let a = !1;",
        "let a = -true;",
        "let mut a = 1; a = false;",
        "let x = 1 + true;",
    ] {
        check(source, Some("Type mismatch"), false);
    }
}

#[test]
#[cfg(target_os = "linux")]
fn unary_inference_and_nil_call_return() {
    check(
        r#"
extern fn check(n: Int, b: Bool);
fn run() {
    let flag = !false;
    let delta = -1;
    ret check(44 + delta, flag);
}
run();
"#,
        None,
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn inferred_and_contextual_constructors() {
    check(
        r#"
extern fn check(n: Int, b: Bool);
struct Box<T> { let item: T; }
fn take(b: Box<Bool>) -> Bool { ret b.item; }
fn make() -> Box<Int> { ret new Box { item: 43 }; }
let a = new Box { item: 43 };
let b: Box<Bool> = new Box { item: true };
let c = make();
check(a.item, take(new Box { item: true }));
check(c.item, b.item);
"#,
        None,
        true,
    );
}

#[test]
fn repeated_type_parameter_must_agree() {
    check(
        "struct Pair<T> { let x: T; let y: T; } let p = new Pair { x: true, y: 42 };",
        Some("Type mismatch"),
        false,
    );
    check(
        "struct Phantom<T> { let id: Int; } let p = new Phantom { id: 1 };",
        Some("Cannot infer type"),
        false,
    );
}
