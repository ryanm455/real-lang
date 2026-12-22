use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use serde_json::json;

fn write(root: &Path, file: &str, source: &str) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, source).unwrap();
}

fn manifest(
    root: &Path,
    file: &str,
    name: &str,
    version: &str,
    entry: &str,
    dependencies: &[(&str, &str, &str)],
) {
    let dependencies = dependencies
        .iter()
        .map(|(name, version, path)| json!({"name": name, "version": version, "path": path}))
        .collect::<Vec<_>>();
    write(root, file, &json!({
        "format": 1, "name": name, "version": version, "entry": entry, "dependencies": dependencies
    }).to_string());
}

fn build(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cli"))
        .current_dir(root.parent().unwrap())
        .arg("--manifest-path")
        .arg(root.join("real.json"))
        .arg("-o")
        .arg(root.join("program"))
        .args(args)
        .output()
        .unwrap()
}

fn rejects(root: &Path, args: &[&str], message: &str) {
    let output = build(root, args);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "unexpected success: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(stderr.contains(message), "{stderr}");
}

fn local_packages() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("app");
    manifest(
        &project,
        "real.json",
        "app",
        "1.0.0",
        "src/main.rl",
        &[("math", "1.2.0", "vendor/math")],
    );
    write(
        &project,
        "src/main.rl",
        "import {sum} from math; import {twice} from math::ops; print(sum(20, twice(11)));",
    );
    manifest(
        &project,
        "vendor/math/real.json",
        "math",
        "1.2.0",
        "src/lib.rl",
        &[("base", "2.0.1", "../base")],
    );
    write(
        &project,
        "vendor/math/src/lib.rl",
        "import {offset} from base; pub fn sum(a: Int, b: Int) -> Int { ret offset(a + b); }",
    );
    write(
        &project,
        "vendor/math/src/ops.rl",
        "pub fn twice(n: Int) -> Int { ret n * 2; }",
    );
    manifest(
        &project,
        "vendor/base/real.json",
        "base",
        "2.0.1",
        "lib.rl",
        &[],
    );
    write(
        &project,
        "vendor/base/lib.rl",
        "pub fn offset(n: Int) -> Int { ret n; }",
    );
    (tmp, project)
}

#[cfg(target_os = "linux")]
#[test]
fn repeat_native_locked_builds_resolve_local_and_transitive_dependencies() {
    let (_tmp, root) = local_packages();
    rejects(&root, &["--locked"], "real.lock is missing");
    let output = build(&root, &["--emit-ir"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let lock = fs::read(root.join("real.lock")).unwrap();
    let parsed: serde_json::Value = serde_json::from_slice(&lock).unwrap();
    let packages = parsed["packages"].as_array().unwrap();
    assert_eq!(
        packages
            .iter()
            .map(|p| p["name"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["app", "base", "math"]
    );
    assert_eq!(packages[1]["manifest"], "vendor/base/real.json");
    assert_eq!(packages[2]["version"], "1.2.0");
    let ir = fs::read(root.join("program.ll")).unwrap();
    let native = fs::read(root.join("program")).unwrap();
    for _ in 0..2 {
        let output = build(&root, &["--emit-ir", "--locked"]);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(fs::read(root.join("real.lock")).unwrap(), lock);
        assert_eq!(fs::read(root.join("program.ll")).unwrap(), ir);
        assert_eq!(fs::read(root.join("program")).unwrap(), native);
        let program = Command::new(root.join("program")).output().unwrap();
        assert!(program.status.success());
        assert_eq!(program.stdout, b"42\n");
        assert!(program.stderr.is_empty());
    }
    manifest(
        &root,
        "real.json",
        "app",
        "1.0.1",
        "src/main.rl",
        &[("math", "1.2.0", "vendor/math")],
    );
    rejects(&root, &["--locked"], "does not match the package graph");
    assert_eq!(fs::read(root.join("real.lock")).unwrap(), lock);
}

#[test]
fn rejects_mismatched_versions_and_missing_local_sources() {
    let (_tmp, root) = local_packages();
    manifest(
        &root,
        "real.json",
        "app",
        "1.0.0",
        "src/main.rl",
        &[("math", "1.2.1", "vendor/math")],
    );
    rejects(
        &root,
        &["--analyze-only"],
        "requires version 1.2.1, found 1.2.0",
    );
    manifest(
        &root,
        "real.json",
        "app",
        "1.0.0",
        "src/main.rl",
        &[("ghost", "1.0.0", "vendor/ghost")],
    );
    rejects(
        &root,
        &["--analyze-only"],
        "Cannot resolve dependency directory",
    );
    fs::create_dir_all(root.join("vendor/ghost")).unwrap();
    rejects(
        &root,
        &["--analyze-only"],
        "Cannot resolve dependency manifest",
    );
}

#[test]
fn rejects_cycles_conflicting_sources_and_package_boundaries() {
    let (_tmp, root) = local_packages();
    manifest(
        &root,
        "vendor/base/real.json",
        "base",
        "2.0.1",
        "lib.rl",
        &[("app", "1.0.0", "../..")],
    );
    rejects(&root, &["--analyze-only"], "Package dependency cycle");
    manifest(
        &root,
        "vendor/base/real.json",
        "base",
        "2.0.1",
        "lib.rl",
        &[],
    );
    manifest(
        &root,
        "vendor/other-base/real.json",
        "base",
        "2.0.1",
        "other.rl",
        &[],
    );
    write(
        &root,
        "vendor/other-base/other.rl",
        "pub fn offset(n: Int) -> Int { ret n + 1; }",
    );
    manifest(
        &root,
        "real.json",
        "app",
        "1.0.0",
        "src/main.rl",
        &[
            ("base", "2.0.1", "vendor/other-base"),
            ("math", "1.2.0", "vendor/math"),
        ],
    );
    rejects(
        &root,
        &["--analyze-only"],
        "Conflicting sources for package base",
    );
    manifest(
        &root,
        "real.json",
        "app",
        "1.0.0",
        "src/main.rl",
        &[("math", "1.2.0", "vendor/math")],
    );
    write(&root, "src/main.rl", "import {offset} from base;");
    rejects(&root, &["--analyze-only"], "Cannot find module base");
}

#[test]
fn rejects_duplicate_dependencies_invalid_paths_and_unsupported_formats() {
    let (tmp, root) = local_packages();
    manifest(
        &root,
        "real.json",
        "app",
        "1.0.0",
        "src/main.rl",
        &[
            ("math", "1.2.0", "vendor/math"),
            ("math", "1.2.0", "vendor/math"),
        ],
    );
    rejects(&root, &["--analyze-only"], "Duplicate dependency math");
    manifest(
        &root,
        "real.json",
        "app",
        "1.0.0",
        "src/main.rl",
        &[("external", "1.0.0", "..")],
    );
    rejects(&root, &["--analyze-only"], "inside the project root");
    write(tmp.path(), "outside.rl", "print(42);");
    manifest(&root, "real.json", "app", "1.0.0", "../outside.rl", &[]);
    rejects(&root, &["--analyze-only"], "inside its package");
    write(
        &root,
        "real.json",
        r#"{"format":2,"name":"app","version":"1.0.0","entry":"src/main.rl"}"#,
    );
    rejects(&root, &["--analyze-only"], "Unsupported manifest format 2");
}

#[cfg(unix)]
#[test]
fn an_existing_lock_symlink_is_not_followed() {
    let (tmp, root) = local_packages();
    write(tmp.path(), "external-lock", "untouched");
    std::os::unix::fs::symlink(tmp.path().join("external-lock"), root.join("real.lock")).unwrap();
    rejects(&root, &["--analyze-only"], "Lock must be a regular file");
    assert_eq!(
        fs::read_to_string(tmp.path().join("external-lock")).unwrap(),
        "untouched"
    );
}
