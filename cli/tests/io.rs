#[cfg(target_os = "linux")]
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

#[cfg(target_os = "linux")]
fn run_in(dir: &Path, source: &str, stdin: &[u8]) -> Output {
    fs::write(dir.join("main.rl"), source).unwrap();
    let build = Command::new(env!("CARGO_BIN_EXE_cli"))
        .current_dir(dir)
        .args(["main.rl", "-o", "program"])
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let mut child = Command::new(dir.join("program"))
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    let run = child.wait_with_output().unwrap();
    assert!(run.status.success(), "{run:?}");
    assert!(run.stderr.is_empty(), "{run:?}");
    run
}

#[test]
#[cfg(target_os = "linux")]
fn input_distinguishes_blank_lines_invalid_utf8_final_line_and_eof() {
    let dir = tempfile::tempdir().unwrap();
    let source = include_str!("../../examples/io.rl").replace(
        "print(match readLine() {",
        "for line in range(0, 9) { print(match readLine() {",
    ) + "}";
    let input =
        b"\nZo\xc3\xab\r\n\xc0\xaf\n\xed\xa0\x80\n\xf4\x90\x80\x80\n\xe2\x82\nA\x00B\nfinal\r";
    let run = run_in(dir.path(), &source, input);
    assert_eq!(
        run.stdout,
        concat!(
            "line: \nline: Zoë\n",
            "input is not UTF-8\ninput is not UTF-8\n",
            "input is not UTF-8\ninput is not UTF-8\n",
            "line: A\0B\nline: final\r\nend of input\n"
        )
        .as_bytes(),
    );
}

#[test]
#[cfg(target_os = "linux")]
fn file_errors_and_early_return_cleanup_are_observable_without_a_c_fixture() {
    let dir = tempfile::tempdir().unwrap();
    // Verify openWrite truncates, and that Drop flushes before the program rereads.
    fs::write(
        dir.path().join("roundtrip.txt"),
        "old contents should not survive",
    )
    .unwrap();
    fs::write(dir.path().join("guard"), "must stay intact").unwrap();
    fs::write(dir.path().join("invalid.txt"), b"prefix\xffsuffix").unwrap();
    fs::write(dir.path().join("empty.txt"), b"").unwrap();
    let run = run_in(dir.path(), include_str!("fixtures/io_files.rl"), b"");
    assert_eq!(
        run.stdout,
        concat!(
            "open failed\ninvalid path\nwrote 9\nZoë\0😀\nread failed\ninvalid UTF-8\n",
            "empty=0\nwrong mode\nexplicit close\nclosed\n"
        )
        .as_bytes(),
    );
    assert_eq!(
        fs::read(dir.path().join("roundtrip.txt")).unwrap(),
        "Zoë\0😀".as_bytes()
    );
    assert_eq!(
        fs::read(dir.path().join("guard")).unwrap(),
        b"must stay intact"
    );
}

#[test]
fn file_storage_cannot_be_forged_or_extracted() {
    use std::{fs, process::Command};

    for (source, diagnostic) in [
        (
            r#"let x = new File {};"#,
            "Use File.openRead or File.openWrite",
        ),
        (
            r#"fn bad(consuming file: File) { let moved = file; let another = file; }"#,
            "moved",
        ),
        (
            r#"fn bad(file: File) { let handle = file.handle; }"#,
            "File storage is private",
        ),
        (
            r#"fn bad(mut file: File, other: File) { file.handle = other.handle; }"#,
            "File storage is private",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("main.rl"), source).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_cli"))
            .current_dir(dir.path())
            .args(["--analyze-only", "main.rl"])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.code(), Some(1), "{source}: {stderr}");
        assert!(stderr.contains(diagnostic), "{source}: {stderr}");
    }
}

#[test]
fn imported_modules_cannot_see_file_internals_or_raw_stdio() {
    use std::{fs, process::Command};

    for (source, diagnostic) in [
        (
            "pub fn bad(file: File) { let x = file.handle; }",
            "File storage is private",
        ),
        (
            "type Alias = File; pub fn bad() { let x = new Alias {}; }",
            "Use File.openRead or File.openWrite",
        ),
        (
            "type Alias = File; pub fn bad(file: Alias) { let x = file.handle; }",
            "File storage is private",
        ),
        (
            "pub fn bad() { let x = Builtin.io_null(); }",
            "Builtin is private",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("main.rl"), "import {bad} from lib;").unwrap();
        fs::write(dir.path().join("lib.rl"), source).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_cli"))
            .current_dir(dir.path())
            .args(["--analyze-only", "main.rl"])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.code(), Some(1), "{source}: {stderr}");
        assert!(stderr.contains(diagnostic), "{source}: {stderr}");
        assert!(stderr.contains("lib.rl:1:"), "{source}: {stderr}");
    }
}

#[test]
fn a_user_io_filename_cannot_impersonate_the_bundled_library() {
    use std::{fs, process::Command};

    let dir = tempfile::tempdir().unwrap();
    let source = "<std/io.rl>";
    fs::create_dir(dir.path().join("<std")).unwrap();
    fs::write(
        dir.path().join(source),
        "fn bad(file: File) { let x = file.handle; }",
    )
    .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_cli"))
        .current_dir(dir.path())
        .args(["--analyze-only", source])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("File storage is private"), "{stderr}");
}
