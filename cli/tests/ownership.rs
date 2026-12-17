use std::{fs, path::Path, process::Command};

const RESOURCE: &str = r#"
extern fn observe(n: Int);
extern fn release(n: Int);
struct Resource: Drop {
    let id: Int;
    fn drop(self: Resource) -> Nil { release(self.id); }
}
"#;

fn check(source: &str, expected: &str, run: bool) {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("test.rl");
    let binary = dir.path().join("program");
    fs::write(&input, format!("{RESOURCE}\n{source}")).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cli"));
    cmd.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap())
        .arg(input);
    if run {
        cmd.args(["-I", "cli/tests/fixtures/ownership.c", "-o"])
            .arg(&binary);
    } else {
        cmd.arg("--analyze-only");
    }
    let result = cmd.output().unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr);
    if run {
        assert!(result.status.success(), "{stderr}");
        let result = Command::new(binary).output().unwrap();
        assert!(result.status.success());
        assert_eq!(String::from_utf8(result.stdout).unwrap().trim(), expected);
    } else {
        assert_eq!(result.status.code(), Some(1), "{stderr}");
        assert!(stderr.contains(expected), "{stderr}");
    }
}

#[test]
#[cfg(target_os = "linux")]
fn final_use_and_final_declaration() {
    check(
        r#"
fn read() {
    let x = new Resource { id: 1 };
    observe(x.id);
}
fn create() {
    let x = new Resource { id: 2 };
}
read();
create();
"#,
        "read1 drop1 drop2",
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn transfer_and_early_return() {
    check(
        r#"
fn make(early: Bool) -> Resource {
    let outer = new Resource { id: 1 };
    if early {
        let inner = new Resource { id: 2 };
        ret inner;
    }
    ret outer;
}
fn demo() {
    let a = make(true);
    let b = make(false);
    observe(a.id);
    observe(b.id);
}
demo();
"#,
        "drop1 read2 read1 drop1 drop2",
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn shadow_move_borrow_and_replace() {
    check(
        r#"
fn read(x: Resource) { observe(x.id); }
fn demo() {
    let x = new Resource { id: 1 };
    let x = new Resource { id: 2 };
    let mut y = x;
    read(y);
    y = new Resource { id: 3 };
    read(y);
}
demo();
"#,
        "read2 drop2 read3 drop3 drop1",
        true,
    );
}

#[test]
fn use_after_move() {
    check(
        "fn demo() { let x = new Resource { id: 1 }; let y = x; observe(x.id); }",
        "Use of moved value",
        false,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn return_expression_precedes_cleanup_on_both_paths() {
    check(
        r#"
fn inspect(x: Resource) -> Int { observe(x.id); ret x.id; }
fn choose(flag: Bool) -> Int {
    let x = new Resource { id: 4 };
    if flag { ret inspect(x); } else { ret x.id; }
}
observe(choose(true));
observe(choose(false));
"#,
        "read4 drop4 read4 drop4 read4",
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn branch_local_shadow_and_reinitialization() {
    check(
        r#"
fn demo() {
    let mut x = new Resource { id: 1 };
    if true {
        let x = new Resource { id: 2 };
        observe(x.id);
    }
    let y = x;
    x = new Resource { id: 3 };
    observe(x.id);
}
demo();
"#,
        "read2 drop2 read3 drop1 drop3",
        true,
    );
}

#[test]
fn cannot_move_borrowed_parameter() {
    check(
        "fn bad(x: Resource) -> Resource { ret x; }",
        "Cannot move borrowed parameter",
        false,
    );
}

#[test]
fn rejects_conditional_move() {
    check(
        "fn bad(flag: Bool) { let x = new Resource { id: 1 }; if flag { let y = x; } }",
        "moved on only some paths",
        false,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn independent_destructors_and_discarded_results() {
    check(
        r#"
struct Other: Drop {
    let id: Int;
    fn drop(self: Other) -> Nil { observe(self.id); }
}
fn make() -> Resource { ret new Resource { id: 8 }; }
fn demo() {
    let x = new Resource { id: 1 };
    let y = new Other { id: 2 };
    make();
}
demo();
"#,
        "drop8 read2 drop1",
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn reassignment_evaluates_rhs_before_destruction() {
    check(
        r#"
fn next(old: Resource) -> Resource {
    observe(old.id);
    ret new Resource { id: 9 };
}
fn demo() {
    let mut x = new Resource { id: 1 };
    x = next(x);
    x = x;
    observe(x.id);
}
demo();
"#,
        "read1 drop1 read9 drop9",
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn loop_return_exits_both_scopes() {
    check(
        r#"
fn demo(flag: Bool) {
    let outer = new Resource { id: 1 };
    while flag {
        let inner = new Resource { id: 2 };
        ret;
    }
    observe(outer.id);
}
demo(true);
demo(false);
"#,
        "drop2 drop1 read1 drop1",
        true,
    );
}

#[test]
fn double_move() {
    check(
        "fn bad() { let x = new Resource { id: 1 }; let y = x; let z = x; }",
        "Ownership moved here",
        false,
    );
}

#[test]
fn cannot_hide_resource_in_scalar_return() {
    check(
        "fn bad() -> Int { let x = new Resource { id: 1 }; ret x; }",
        "Invalid return type",
        false,
    );
}

#[test]
fn rejects_resource_capture() {
    check(
        "let x = new Resource { id: 1 }; fn bad() { observe(x.id); }",
        "borrowed parameter",
        false,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn shadowed_globals_keep_separate_cleanup() {
    check(
        "let x = new Resource { id: 1 }; observe(x.id); let x = new Resource { id: 2 }; observe(x.id);",
        "read1 read2 drop2 drop1",
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn returned_multi_field_resource_is_dropped_once() {
    check(
        r#"
struct Handle: Drop {
    let live: Bool;
    let id: Int;
    fn drop(self: Self) { if self.live { release(self.id); } }
}
fn make() -> Handle {
    let tmp = new Resource { id: 1 };
    let h = new Handle { live: true, id: 2 };
    ret h;
}
fn run() {
    let a = make();
    let b = a;
    observe(b.id);
}
run();
"#,
        "drop1 read2 drop2",
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn nested_owners_move_and_drop_in_reverse_order() {
    check(
        r#"
struct Group: Drop {
    let a: Resource;
    let rest: (Resource, Resource);
    fn drop(self: Self) { observe(self.a.id); }
}
fn make() -> Group {
    let a = new Resource { id: 1 };
    ret new Group { a: a, rest: (new Resource { id: 2 }, new Resource { id: 3 }) };
}
fn run() { let x = make(); let y = x; observe(y.a.id); }
run();
make();
"#,
        "read1 read1 drop3 drop2 drop1 read1 drop3 drop2 drop1",
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn arrays_consume_and_destroy_owned_elements_in_reverse_order() {
    check(
        r#"
fn run() {
    let a = new Resource { id: 1 };
    let xs = [a, new Resource { id: 2 }];
    let moved = xs;
    observe(moved.len());
}
run();
"#,
        "read2 drop2 drop1",
        true,
    );
}

#[test]
fn arrays_reject_implicit_resource_copies() {
    for expr in ["xs.clone()", "xs[0]", "xs.push(y)"] {
        check(
            &format!(
                "let xs = [new Resource {{ id: 1 }}]; let y = new Resource {{id:2}}; let z = {expr};"
            ),
            "requires copyable elements",
            false,
        );
    }
}
