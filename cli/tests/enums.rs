mod common;
use common::*;

#[test]
#[cfg(target_os = "linux")]
fn generic_enum_and_optional_greeting() {
    assert_stdout(
        include_str!("../../examples/enums.rl"),
        "Hello, Zoë!\nHello, stranger!\n",
    );
}

#[test]
#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
fn native_tag_alignment_and_shared_active_payloads() {
    assert_stdout(
        include_str!("fixtures/enum_layout.rl"),
        "1\n2\n16\n32\n40\n3\n42\nreal/-\n123/copy\n-/-\nkept\n",
    );
}

#[test]
#[cfg(target_os = "linux")]
fn active_unique_payload_drops_exactly_once() {
    assert_stdout(
        include_str!("fixtures/enum_moves.rl"),
        "1\n1\ndrop 2\n0\ndrop 3\n3\ndrop 5\ndrop 6\ndrop 4\ndrop 1\n",
    );
}

#[test]
fn checks_enum_construction_and_exhaustiveness() {
    for (source, error) in [
        ("enum X { case empty(Nil); }", "Nil cannot be a payload"),
        ("enum X { case a; case a(Int); }", "Duplicate case"),
        ("let x = Optional.bad(1);", "Unknown case"),
        ("let x = Optional.some();", "expects one payload"),
        ("let x = Optional.none(1);", "expects no payload"),
        ("let x = Optional.some(1,2);", "expects one payload"),
        ("let x: Int? = Optional.some(false);", "Type mismatch"),
        ("let x = Optional.none();", "Cannot infer"),
        ("let x = new Optional::<Int> {};", "case constructor"),
        ("let x = Optional.some(1); let y = x.some;", "Use match"),
        (
            "fn unused<T>(x: T?) -> Int {ret match x {some(n)=>1};}",
            "missing case none",
        ),
        ("let x = match 1 {none=>0};", "Expected an enum"),
        (
            "let x = match Optional.some(1) {none=>0,none=>1};",
            "Duplicate match arm",
        ),
        ("let x = match Optional.some(1) {bad=>0};", "Unknown case"),
        (
            "let x = match Optional.some(1) {some=>0,none=>1};",
            "Invalid payload binding",
        ),
        (
            "let x = match Optional.some(1) {some(n)=>n,none(n)=>1};",
            "Invalid payload binding",
        ),
        (
            "let x = match Optional.some(1) {some(n)=>n,none=>false};",
            "Type mismatch",
        ),
        (
            "let x = match Optional.some(1) {some(n)=>n,none=>n};",
            "Undeclared variable",
        ),
        (
            "fn f<T>(x:T?, alt:T) -> T {ret match x {some(n)=>n,none=>alt};}",
            "Copyable",
        ),
    ] {
        assert_error(source, error);
    }
}

#[test]
fn unique_payloads_cannot_be_copied_or_moved_out_of_a_borrow() {
    let defs = "struct R: Drop {fn drop(self: Self) {}} let x = Optional.some(new R {});";
    for (body, error) in [
        ("let y = x; let z = x;", "moved"),
        (
            "let y = match x {some(r)=>r,none=>new R {}};",
            "Cannot move borrowed",
        ),
        (
            "let y = match consuming x {some(r)=>r,none=>new R {}}; let z = x;",
            "moved",
        ),
    ] {
        assert_error(&format!("{defs} {body}"), error);
    }
}
