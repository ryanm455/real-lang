use std::{fs, path::Path, process::Command};

#[test]
#[cfg(target_os = "linux")]
fn shadowed_globals_and_ir_inspection_preserve_behavior() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("shadow.rl");
    fs::write(
        &source,
        r#"
extern fn check(n: Int, flag: Bool);
let x = 42;
fn before() -> Int { ret x + 1; }
let saved = before();
let x = true;
check(saved, x);
check(before(), x);
"#,
    )
    .unwrap();
    let mut previous = None;
    for emit in [false, true, true] {
        let exe = dir.path().join("program");
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cli"));
        cmd.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap())
            .arg(&source)
            .args(["-I", "cli/tests/fixtures/check.c", "-o"])
            .arg(&exe);
        if emit {
            cmd.arg("--emit-ir");
        }
        let output = cmd.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(exe.with_extension("ll").exists(), emit);
        if emit {
            let ir = fs::read_to_string(exe.with_extension("ll")).unwrap();
            assert!(ir.contains("call"));
            if let Some(before) = previous {
                assert_eq!(ir, before);
            }
            previous = Some(ir);
        }
        assert!(Command::new(exe).status().unwrap().success());
    }
}

#[test]
#[cfg(target_os = "linux")]
fn out_of_bounds_indices_trap() {
    use std::os::unix::process::ExitStatusExt;
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("bounds.rl");
    let exe = dir.path().join("bounds");
    for (items, index) in [("[]", "0"), ("[42]", "1"), ("[42]", "-1")] {
        for op in ["let n = a[i];", "a[i] = 43;"] {
            fs::write(
                &input,
                format!("let mut a: Array<Int> = {items}; a.reserve(8); let i = {index}; {op}"),
            )
            .unwrap();
            let output = Command::new(env!("CARGO_BIN_EXE_cli"))
                .arg(&input)
                .arg("-o")
                .arg(&exe)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let status = Command::new(&exe).current_dir(dir.path()).status().unwrap();
            assert!(
                matches!(status.signal(), Some(4 | 5)),
                "expected a bounds trap for {op}, got {status}"
            );
        }
    }
}

#[cfg(target_os = "linux")]
fn check_allocations(source: &str) {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("allocations.rl");
    let exe = dir.path().join("allocations");
    fs::write(
        &input,
        format!("extern fn counts(allocations: Int, releases: Int);\n{source}"),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cli"))
        .current_dir(dir.path())
        .arg(input)
        .args(["--include=-Wl,--wrap=malloc,--wrap=free", "-I"])
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/allocations.c"))
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        Command::new(exe)
            .current_dir(dir.path())
            .status()
            .unwrap()
            .success()
    );
}

#[test]
#[cfg(target_os = "linux")]
fn append_allocates_only_when_the_buffer_is_full() {
    check_allocations(
        r#"
fn fill() {
    let mut xs = [0];
    let mut i = 1;
    while i < 1024 { xs.append(i); i = i + 1; }
    counts(11, 10);
    xs.reserve(2048);
    while i < 2048 { xs.append(i); i = i + 1; }
    xs[0] = xs[1024];
    counts(12, 11);
}
fill();
counts(12, 12);
"#,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn copies_share_until_the_first_write_and_release_the_last_reference() {
    check_allocations(
        r#"
fn alias(a: Array<Int>) -> Array<Int> { ret a; }
fn edit() {
    let mut a = [1, 2];
    a.reserve(8);
    let mut b = a;
    let mut c = b.clone();
    let d = alias(c);
    counts(2, 1);
    b.append(3);
    b[0] = 4;
    counts(3, 1);
    c[0] = 5;
    c.append(6);
    counts(4, 1);
    a.reserve(16);
    counts(5, 1);
    let mut e = [7];
    let mut f = e;
    f.append(8);
    e[0] = 9;
    counts(7, 1);
}
edit();
counts(7, 7);
"#,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn nested_detachment_retains_only_live_elements() {
    check_allocations(
        r#"
fn edit() {
    let first = "first";
    let second = first.clone();
    let mut xs = [first, second];
    xs.reserve(12);
    let mut ys = xs;
    let saved = ys[0];
    counts(3, 1);
    ys[0] = "changed";
    counts(5, 1);
    xs.append(saved);
    ys[1] = first;
    counts(5, 1);
}
edit();
counts(5, 5);
"#,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn aggregate_copies_retain_each_buffer_without_allocating() {
    check_allocations(
        r#"
struct Entry { let flag: Bool; let mut values: Array<Int>; let mut title: String; }
fn run() {
    let a = new Entry {flag:true, values:[1], title:"abc"};
    let mut b = a;
    let t = (a, b, a.title);
    let u = t;
    counts(2, 0);
    b.values.append(2);
    b.title = b.title;
    counts(3, 0);
    let mut entries = [t, u];
    let snapshot = entries;
    entries[0] = entries[1];
    counts(5, 0);
}
run();
counts(5, 5);
"#,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn insert_remove_and_pop_reuse_capacity_and_only_detach_on_write() {
    check_allocations(
        r#"
fn edit() {
    let mut a = [1, 2];
    a.reserve(8);
    counts(2, 1);
    a.insert(1, 42);
    let middle = a.remove(1);
    a.pop();
    counts(2, 1);
    let alias = a;
    a.insert(1, middle);
    counts(3, 1);
    a.remove(1);
    a.pop();
    a.pop();
    counts(3, 1);
}
edit();
counts(3, 3);
"#,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn invalid_array_operation_indices_trap_even_with_reserved_space() {
    use std::os::unix::process::ExitStatusExt;
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("bounds.rl");
    let exe = dir.path().join("bounds");
    for op in [
        "a.insert(-1, 3);",
        "a.insert(3, 3);",
        "a.remove(-1);",
        "a.remove(2);",
        "a.remove(9223372036854775807);",
        "a.slice(2, 1);",
        "a.slice(-1, 1);",
        "a.slice(3, 3);",
        "a.slice(0, 3);",
    ] {
        fs::write(&input, format!("let mut a = [1, 2]; a.reserve(8); {op}")).unwrap();
        let built = Command::new(env!("CARGO_BIN_EXE_cli"))
            .arg(&input)
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );
        let status = Command::new(&exe).current_dir(dir.path()).status().unwrap();
        assert!(
            matches!(status.signal(), Some(4 | 5)),
            "expected bounds trap for {op}, got {status}"
        );
    }
}

#[test]
#[cfg(target_os = "linux")]
fn iteration_releases_snapshots_and_ranges_allocate_nothing() {
    check_allocations(
        r#"
fn traverse() {
    let mut values = [10, 20, 30];
    counts(1, 0);
    for item in values {
        if item == 10 {
            values[1] = 99;
            continue;
        }
        break;
    }
    counts(2, 1);
    let mut total = 0;
    for i in range(0, 1000) { total = total + i; }
    counts(2, 1);
}
traverse();
counts(2, 2);
"#,
    );
}

#[test]
fn returning_a_shared_local_elides_its_retain_and_release_but_not_a_borrowed_copy() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("ownership.rl");
    fs::write(
        &input,
        r#"
fn makeFresh() -> Array<Int> {
    let returnOnly = [7, 8];
    ret returnOnly;
}
fn makeBorrowed(borrowedOriginal: Array<Int>) -> Array<Int> { ret borrowedOriginal; }
let owned = makeFresh();
let borrowed = makeBorrowed(owned);
print(borrowed[0]);
"#,
    )
    .unwrap();
    let lowered = Command::new(env!("CARGO_BIN_EXE_cli"))
        .args(["--analyze-only"])
        .arg(input)
        .output()
        .unwrap();
    assert!(
        lowered.status.success(),
        "{}",
        String::from_utf8_lossy(&lowered.stderr)
    );
    let text = String::from_utf8(lowered.stdout).unwrap();
    let local = text
        .split("fn makeFresh ")
        .nth(1)
        .unwrap()
        .split("\n}")
        .next()
        .unwrap();
    assert!(local.contains("ret returnOnly"), "{local}");
    assert!(
        !local.contains("copy(") && !local.contains("_drop("),
        "{local}"
    );
    assert!(text.contains("ret copy(borrowedOriginal)"), "{text}");
}

#[test]
#[cfg(target_os = "linux")]
fn shared_return_transfers_storage_without_allocating_or_leaking() {
    check_allocations(
        r#"
fn make() -> Array<Int> {
    let result = [1, 2];
    ret result;
}
fn alias(borrowed: Array<Int>) -> Array<Int> { ret borrowed; }
fn test() {
    let a = make();
    let b = alias(a);
    counts(1, 0);
}
test();
counts(1, 1);
"#,
    );
}
