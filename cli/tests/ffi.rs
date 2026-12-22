#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[test]
fn exchanges_register_records_and_tuples_with_c_both_ways() {
    use std::{fs, path::Path, process::Command};
    let scratch = tempfile::tempdir().unwrap();
    let binary = scratch.path().join("ffi");
    fs::write(
        scratch.path().join("main.rl"),
        include_str!("fixtures/ffi.rl"),
    )
    .unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ffi.c");
    let build = Command::new(env!("CARGO_BIN_EXE_cli"))
        .current_dir(scratch.path())
        .args(["main.rl", "-I"])
        .arg(fixture)
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(binary).output().unwrap();
    assert!(run.status.success(), "{run:?}");
    assert_eq!(
        run.stdout,
        b"true\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\n"
    );
    assert!(run.stderr.is_empty(), "{run:?}");
}

#[test]
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
fn rejects_foreign_functions_or_fields_using_the_wrong_callable_abi() {
    use std::{fs, process::Command};
    let source = [
        (
            "extern fn raw(value: (Int, Bool)) -> (Int, Bool); let f: fn((Int, Bool)) -> (Int, Bool) = raw;",
            "C aggregate functions must be called by name",
        ),
        (
            "extern fn register(value: fn(Int) -> Int);",
            "Real function values cannot cross the C ABI",
        ),
        (
            "struct Handler { let call: fn(Int) -> Int; let state: Int; } extern fn register(value: Handler);",
            "Real function values cannot cross the C ABI",
        ),
    ];
    for (program, diagnostic) in source {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("main.rl"), program).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_cli"))
            .current_dir(dir.path())
            .arg("main.rl")
            .output()
            .unwrap();
        assert!(!result.status.success(), "{program} unexpectedly compiled");
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains(diagnostic), "{program}: {stderr}");
    }
}
