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
    assert_eq!(run.stdout, b"true\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\n");
    assert!(run.stderr.is_empty(), "{run:?}");
}
