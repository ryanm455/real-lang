#[cfg(target_os = "linux")]
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

#[cfg(target_os = "linux")]
fn write(root: &Path, path: &str, source: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, source).unwrap();
}

#[cfg(target_os = "linux")]
fn test(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cli"))
        .arg("test")
        .arg("--root")
        .arg(root)
        .args(args)
        .output()
        .unwrap()
}

#[test]
#[cfg(target_os = "linux")]
fn discovers_nested_tests_in_stable_order_and_filters_names() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(
        root,
        "tests/test_z.rl",
        r#"testAssert(2 + 2 == 4, "two plus two");"#,
    );
    write(
        root,
        "tests/more/test_middle.rl",
        r#"testAssert(true, "nested");"#,
    );
    write(
        root,
        "tests/test_a.rl",
        r#"testAssert(true, "first in directory");"#,
    );
    write(root, "tests/helper.rl", "intentionally not an entry file!");

    let all = test(root, &[]);
    assert!(all.status.success(), "{all:?}");
    assert!(all.stderr.is_empty(), "{all:?}");
    assert_eq!(
        String::from_utf8(all.stdout).unwrap(),
        "ok tests/more/test_middle.rl\nok tests/test_a.rl\nok tests/test_z.rl\n3 passed, 0 failed\n",
    );
    let filtered = test(root, &["--filter", "middle"]);
    assert!(filtered.status.success(), "{filtered:?}");
    assert_eq!(
        filtered.stdout,
        b"ok tests/more/test_middle.rl\n1 passed, 0 failed\n"
    );
    let no_matches = test(root, &["--filter", "does not match"]);
    assert!(no_matches.status.success(), "{no_matches:?}");
    assert_eq!(no_matches.stdout, b"0 tests matched\n");
}

#[test]
#[cfg(target_os = "linux")]
fn reports_failed_builds_and_assertions_but_runs_remaining_tests() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(root, "tests/test_a_build.rl", "let missing = notDeclared;");
    write(
        root,
        "tests/test_b_runtime.rl",
        r#"testAssert(false, "expected an item");"#,
    );
    write(root, "tests/test_c_parse.rl", "let incomplete = ;");
    write(
        root,
        "tests/test_z_pass.rl",
        r#"testAssert(true, "still ran");"#,
    );

    let all = test(root, &[]);
    assert_eq!(all.status.code(), Some(1), "{all:?}");
    assert_eq!(
        all.stdout,
        b"FAILED tests/test_a_build.rl (build)\nFAILED tests/test_b_runtime.rl (run)\nFAILED tests/test_c_parse.rl (build)\nok tests/test_z_pass.rl\n1 passed, 3 failed\n",
    );
    let stderr = String::from_utf8_lossy(&all.stderr);
    assert!(stderr.contains("tests/test_a_build.rl:"), "{stderr}");
    assert!(stderr.contains("notDeclared"), "{stderr}");
    assert!(stderr.contains("tests/test_c_parse.rl:"), "{stderr}");
    assert!(stderr.contains("Unexpected token"), "{stderr}");
    assert!(
        stderr.contains("tests/test_b_runtime.rl: exited with"),
        "{stderr}"
    );
    assert!(
        stderr.contains("assertion failed: expected an item"),
        "{stderr}"
    );
}

#[test]
#[cfg(target_os = "linux")]
fn manifest_tests_use_the_application_module_graph_and_verify_existing_locks() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(
        root,
        "real.json",
        r#"{"format":1,"name":"app","version":"1.0.0","entry":"src/main.rl",
            "dependencies":[{"name":"math","version":"1.0.0","path":"vendor/math"}]}"#,
    );
    write(root, "src/main.rl", "print(0);");
    write(root, "src/internal.rl", "pub fn one() -> Int { ret 1; }");
    write(
        root,
        "vendor/math/real.json",
        r#"{"format":1,"name":"math","version":"1.0.0","entry":"lib.rl","dependencies":[]}"#,
    );
    write(
        root,
        "vendor/math/lib.rl",
        "pub fn twice(n: Int) -> Int { ret n * 2; }",
    );
    write(
        root,
        "tests/deep/test_graph.rl",
        r#"import {one} from internal;
           import {twice} from math;
           testAssert(twice(one()) == 2, "both imported modules use the package graph");"#,
    );
    write(
        root,
        "tests/test_standalone.rl",
        r#"testAssert(true, "another test entry");"#,
    );

    let initial = test(root, &[]);
    assert!(initial.status.success(), "{initial:?}");
    assert_eq!(
        initial.stdout,
        b"ok tests/deep/test_graph.rl\nok tests/test_standalone.rl\n2 passed, 0 failed\n"
    );
    assert!(!root.join("real.lock").exists());
    let missing_lock = test(root, &["--locked"]);
    assert_eq!(missing_lock.status.code(), Some(1), "{missing_lock:?}");
    assert!(String::from_utf8_lossy(&missing_lock.stderr).contains("real.lock is missing"));

    let manifest = root.join("real.json");
    let build = Command::new(env!("CARGO_BIN_EXE_cli"))
        .arg("--manifest-path")
        .arg(&manifest)
        .arg("-o")
        .arg(root.join("program"))
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");
    let lock = fs::read(root.join("real.lock")).unwrap();

    let locked = Command::new(env!("CARGO_BIN_EXE_cli"))
        .arg("test")
        .arg("--manifest-path")
        .arg(&manifest)
        .args(["--locked", "--filter", "graph"])
        .output()
        .unwrap();
    assert!(locked.status.success(), "{locked:?}");
    assert_eq!(
        locked.stdout,
        b"ok tests/deep/test_graph.rl\n1 passed, 0 failed\n"
    );
    assert_eq!(fs::read(root.join("real.lock")).unwrap(), lock);
}
