use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn write(dir: &Path, name: &str, source: &str) {
    let path = dir.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, source).unwrap();
}

fn run(dir: &Path, argv: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cli"))
        .current_dir(dir)
        .args(argv)
        .output()
        .unwrap()
}

fn success(output: &Output) {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn multi_module_docs_are_sorted_public_and_reproducible() {
    fn create(dir: &Path, reverse_imports: bool) {
        let imports = if reverse_imports {
            "import {touch} from zeta; import {Read} from alpha;"
        } else {
            "import {Read} from alpha; import {touch} from zeta;"
        };
        write(
            dir,
            "main.rl",
            &format!(
                r#"{imports}
pub fn zebra() -> Int {{ ret secret(); }}
pub fn façade<T: Read<Item: Copyable>>(consuming value: T) -> T {{ ret value; }}
fn secret() -> Int {{ ret 98765; }}
pub fn apple(x: Int?) -> Int? {{ ret x; }}
"#
            ),
        );
        write(
            dir,
            "zeta.rl",
            "pub fn touch(mut value: Int) { value = value + 1; }
             pub fn invoke(callback: fn(Int) -> Int, value: Int) -> Int { ret callback(value); }",
        );
        write(
            dir,
            "alpha.rl",
            r#"
pub protocol Read {
    type Item;
    fn read(self: Self) -> Self.Item;
}
pub struct Box<T: Copyable> {
    let value: T;
    type Hidden = Int;
    pub type View<U> = (T, U);
    pub fn get(self: Self) -> T { ret self.value; }
    fn secret_method(self: Self) -> Int { ret 423; }
}
pub enum Choice<T> { case none; case some(T); }
pub type Names<T> = Array<T>;
struct PrivateType {}
"#,
        );
    }
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    create(first.path(), false);
    create(second.path(), true);
    let first_output = run(first.path(), &["main.rl", "--emit-docs"]);
    let second_output = run(second.path(), &["main.rl", "--emit-docs"]);
    success(&first_output);
    success(&second_output);
    assert_eq!(first_output.stdout, second_output.stdout);
    assert_eq!(
        String::from_utf8(first_output.stdout).unwrap(),
        include_str!("fixtures/api_docs.md")
    );
    assert!(!first.path().join("main").exists());
    let file = run(second.path(), &["--emit-docs", "-o", "API.md", "main.rl"]);
    success(&file);
    assert!(file.stdout.is_empty());
    assert_eq!(
        fs::read(second.path().join("API.md")).unwrap(),
        second_output.stdout
    );
}

#[test]
fn manifest_docs_omit_dependencies_and_never_write_the_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    write(
        root,
        "real.json",
        r#"{"format":1,"name":"app","version":"1.0.0","entry":"src/main.rl","dependencies":[{"name":"dep","version":"1.0.0","path":"vendor/dep"}]}"#,
    );
    write(
        root,
        "src/main.rl",
        "import {transform} from dep; pub fn run(value: Int) -> Int { ret transform(value); }",
    );
    write(
        root,
        "vendor/dep/real.json",
        r#"{"format":1,"name":"dep","version":"1.0.0","entry":"lib.rl","dependencies":[]}"#,
    );
    write(
        root,
        "vendor/dep/lib.rl",
        "pub fn transform(value: Int) -> Int { ret value; }",
    );
    let out = run(root, &["--manifest-path", "real.json", "--emit-docs"]);
    success(&out);
    let markdown = String::from_utf8(out.stdout).unwrap();
    assert!(
        markdown.contains("pub fn run(value: Int) -> Int;"),
        "{markdown}"
    );
    assert!(!markdown.contains("transform"), "{markdown}");
    assert!(!root.join("real.lock").exists());
    let locked = run(
        root,
        &["--manifest-path", "real.json", "--locked", "--emit-docs"],
    );
    assert!(!locked.status.success());
    assert!(String::from_utf8_lossy(&locked.stderr).contains("real.lock is missing"));
    assert!(!root.join("real.lock").exists());
}

#[test]
fn docs_validate_visibility_without_writing_partial_output() {
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "main.rl",
        "import {hidden} from other; pub fn visible() {}",
    );
    write(tmp.path(), "other.rl", "fn hidden() {}");
    let output = run(tmp.path(), &["main.rl", "--emit-docs", "-o", "API.md"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("hidden is private"));
    assert!(!tmp.path().join("API.md").exists());
}

#[test]
fn docs_mode_cannot_be_combined_with_native_test_execution() {
    let tmp = tempfile::tempdir().unwrap();
    let output = run(tmp.path(), &["--emit-docs", "test"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("cannot be combined with the test subcommand")
    );
}
