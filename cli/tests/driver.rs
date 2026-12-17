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
        fs::write(
            &input,
            format!("let a: Array<Int> = {items}; let i = {index}; let n = a[i];"),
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
            "expected a bounds trap, got {status}"
        );
    }
}
