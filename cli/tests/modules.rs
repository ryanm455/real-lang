use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    for (name, contents) in files {
        let path = dir.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    let main = dir.path().join("main.rl");
    (dir, main)
}

fn analyze(main: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cli"))
        .arg(main)
        .arg("--analyze-only")
        .output()
        .unwrap()
}

fn rejects(files: &[(&str, &str)], message: &str, file: &str) {
    let (_dir, main) = project(files);
    let output = analyze(&main);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(stderr.contains(message), "{stderr}");
    assert!(stderr.contains(file), "{stderr}");
}

#[cfg(target_os = "linux")]
#[test]
fn native_generic_imports_are_deterministic_and_private_names_do_not_collide() {
    let (dir, main) = project(&[
        (
            "main.rl",
            r#"
import {Sample, read} from tools::sample;
import {extra} from tools::extra;
import {Score, Identity} from model;
let sample = new Sample { n: 40 };
let answer: Identity<Score> = read::<Sample>(sample) + extra();
print(answer);
"#,
        ),
        (
            "tools/sample.rl",
            r#"
import {Read, Box} from model;
pub struct Sample: Read {
    let n: Int;
    pub fn read(self: Self) -> Int { ret self.n; }
}
fn adjust(n: Int) -> Int { ret n + 1; }
pub fn read<T: Read>(value: T) -> Int {
    let boxed = new Box::<Int> { value: value.read() };
    ret adjust(boxed.value);
}
"#,
        ),
        (
            "tools/extra.rl",
            r#"
import {Box} from model;
fn adjust(n: Int) -> Int { ret n - 1; }
pub fn extra() -> Int {
    let box = new Box::<Int> { value: 2 };
    ret adjust(box.value);
}
"#,
        ),
        (
            "model.rl",
            r#"
pub protocol Read { fn read(self: Self) -> Int; }
pub struct Box<T> { let value: T; }
pub type Score = Int;
pub type Identity<T> = T;
"#,
        ),
    ]);
    let exe = dir.path().join("binary");
    let mut previous = None;
    for _ in 0..2 {
        let output = Command::new(env!("CARGO_BIN_EXE_cli"))
            .args(["--emit-ir", "-o"])
            .arg(&exe)
            .arg(&main)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let output = Command::new(&exe).output().unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"42\n");
        assert!(output.stderr.is_empty());
        let ir = fs::read(exe.with_extension("ll")).unwrap();
        if let Some(previous) = previous.replace(ir.clone()) {
            assert_eq!(ir, previous);
        }
    }
}

#[test]
fn imported_name_is_shadowed_by_parameters_and_locals() {
    let (_dir, main) = project(&[
        (
            "main.rl",
            "import {score} from helper; fn add(score: Int) -> Int { let score = score + 1; ret score; } let x: Int = add(score());",
        ),
        ("helper.rl", "pub fn score() -> Int { ret 4; }"),
    ]);
    let output = analyze(&main);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn rejects_private_names_and_does_not_reexport_transitive_imports() {
    rejects(
        &[
            ("main.rl", "import {secret} from lib;"),
            ("lib.rl", "fn secret() -> Int { ret 42; }"),
        ],
        "secret is private in module lib",
        "main.rl",
    );
    rejects(
        &[
            ("main.rl", "import {answer} from bridge;"),
            ("bridge.rl", "import {answer} from lib;"),
            ("lib.rl", "pub fn answer() -> Int { ret 42; }"),
        ],
        "Module bridge does not declare answer",
        "main.rl",
    );
    rejects(
        &[
            ("main.rl", "import {answer} from lib;\nsecret();"),
            (
                "lib.rl",
                "fn secret() -> Int { ret 42; } pub fn answer() -> Int { ret secret(); }",
            ),
        ],
        "secret",
        "main.rl:2:",
    );
}

#[test]
fn rejects_duplicate_imports_and_declarations() {
    rejects(
        &[
            ("main.rl", "import {f} from left;\nimport {f} from right;"),
            ("left.rl", "pub fn f() {}"),
            ("right.rl", "pub fn f() {}"),
        ],
        "Duplicate name f in import",
        "main.rl:2:",
    );
    rejects(
        &[
            ("main.rl", "import {f} from lib;"),
            ("lib.rl", "pub fn f() {}\nfn f() {}"),
        ],
        "Duplicate name f in module lib",
        "lib.rl:2:",
    );
}

#[test]
fn reports_missing_module_and_cycle_at_import_site() {
    rejects(
        &[("main.rl", "import {run} from lost::path;")],
        "Cannot find module lost::path",
        "main.rl:1:",
    );
    rejects(
        &[
            ("main.rl", "import {a} from left;"),
            ("left.rl", "import {b} from right; pub fn a() {}"),
            (
                "right.rl",
                "// closes the cycle\nimport {a} from left; pub fn b() {}",
            ),
        ],
        "Cyclic module import: left.rl -> right.rl -> left.rl",
        "right.rl:2:",
    );
}

#[test]
fn imported_user_sources_keep_file_locations_and_cannot_access_intrinsics() {
    rejects(
        &[
            ("main.rl", "import {bad} from lib;"),
            (
                "lib.rl",
                "// still user code\npub fn bad() { Builtin.write_byte(0); }",
            ),
        ],
        "private",
        "lib.rl:2:",
    );
    rejects(
        &[
            ("main.rl", "import {bad} from lib;"),
            (
                "lib.rl",
                "// still user code\npub fn bad(n: Int) { let raw = n.value; }",
            ),
        ],
        "Primitive storage is private",
        "lib.rl:2:",
    );
    rejects(
        &[
            ("main.rl", "import {bad} from lib;"),
            (
                "lib.rl",
                "// semantic error in a dependency\npub fn bad() -> Int { ret true; }",
            ),
        ],
        "Invalid return type",
        "lib.rl:2:",
    );
    rejects(
        &[
            ("main.rl", "import {bad} from lib;"),
            ("lib.rl", "// no implicit initialization\nprint(1);"),
        ],
        "not executable statements",
        "lib.rl:2:",
    );
}

#[cfg(unix)]
#[test]
fn module_path_cannot_follow_symlink_out_of_project() {
    let (outside, _) = project(&[("outside.rl", "pub fn run() {}")]);
    let (dir, main) = project(&[("main.rl", "import {run} from link;")]);
    std::os::unix::fs::symlink(
        outside.path().join("outside.rl"),
        dir.path().join("link.rl"),
    )
    .unwrap();
    let output = analyze(&main);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(stderr.contains("outside the project root"), "{stderr}");
}

#[cfg(unix)]
#[test]
fn a_user_file_spelled_like_bundled_stdlib_is_not_trusted() {
    let (dir, _) = project(&[("<std/int.rl>", "fn bad(n: Int) { let raw = n.value; }")]);
    let output = Command::new(env!("CARGO_BIN_EXE_cli"))
        .current_dir(dir.path())
        .args(["<std/int.rl>", "--analyze-only"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Primitive storage is private"), "{stderr}");
}

#[test]
fn an_imported_alias_cannot_name_string_storage() {
    rejects(
        &[
            ("main.rl", "import {Bad} from lib; let bad: Bad;"),
            (
                "lib.rl",
                "// still user code\npub type Bad = String.Storage;",
            ),
        ],
        "String storage is private",
        "lib.rl:2:",
    );
}

#[cfg(target_os = "linux")]
#[test]
fn imported_functions_support_callable_signatures_using_module_types() {
    let (dir, main) = project(&[
        (
            "main.rl",
            "import {Item, read, apply} from helper;
             let f: fn(Item) -> Int = read;
             print(apply(f, new Item { value: 8 }));",
        ),
        (
            "helper.rl",
            "pub struct Item { let value: Int; }
             pub fn read(x: Item) -> Int { ret x.value; }
             pub fn apply(f: fn(Item) -> Int, x: Item) -> Int { ret f(x); }",
        ),
    ]);
    let executable = dir.path().join("program");
    let build = Command::new(env!("CARGO_BIN_EXE_cli"))
        .arg(main)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let output = Command::new(executable).output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"8\n");
    assert!(output.stderr.is_empty());
}

#[cfg(target_os = "linux")]
#[test]
fn imported_closure_can_capture_module_data_and_qualify_parameter_types() {
    let (dir, main) = project(&[
        (
            "main.rl",
            "import {Item, with_offset} from helper;
             let f = with_offset(4);
             print(f(new Item { value: 8 }));",
        ),
        (
            "helper.rl",
            "pub struct Item { let value: Int; }
             pub fn with_offset(offset: Int) -> fn(Item) -> Int {
                 ret fn(item: Item) { ret item.value + offset; };
             }",
        ),
    ]);
    let executable = dir.path().join("program");
    let build = Command::new(env!("CARGO_BIN_EXE_cli"))
        .arg(main)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let output = Command::new(executable).output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"12\n");
    assert!(output.stderr.is_empty());
}
