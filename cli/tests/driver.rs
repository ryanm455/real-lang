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

#[test]
#[cfg(target_os = "linux")]
fn append_allocates_only_when_the_buffer_is_full() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("allocations.rl");
    let exe = dir.path().join("allocations");
    fs::write(
        &input,
        r#"
extern fn counts(allocations: Int, releases: Int);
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
