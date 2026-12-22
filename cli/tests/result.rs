mod common;
use common::*;

#[test]
#[cfg(unix)]
fn result_example_handles_success_and_both_recoverable_failures() {
    assert_stdout(
        include_str!("../../examples/result.rl"),
        "listening on 8080\ninvalid port 0\nport missing\n",
    );
}

#[test]
#[cfg(unix)]
fn nested_results_transfer_and_drop_only_the_active_payload() {
    assert_stdout(
        include_str!("fixtures/result_moves.rl"),
        "guard 1\nguard 3\nticket 10\nguard 4\n10\nguard 1\nguard 2\ninput error 20\nguard 3\nAPI error 21\nguard 4\n21\n",
    );
}

#[test]
fn validates_result_types_and_exhaustiveness() {
    for (source, error) in [
        (
            "let x: Result<Int, Bool> = Result.ok(42); let y = match x {ok(n) => n};",
            "missing case err",
        ),
        (
            "let x: Result<Int, Bool> = Result.err(false); let y = match x {err(e) => 0};",
            "missing case ok",
        ),
        (
            "let x: Result<Int, Bool> = Result.err(42);",
            "Type mismatch",
        ),
        ("let x = Result.ok(42);", "Cannot infer"),
        (
            "let x: Result<Int, String> = Result.err::<Int, Bool>(false);",
            "Type mismatch",
        ),
    ] {
        assert_error(source, error);
    }
}

#[test]
fn unique_result_payload_cannot_escape_a_borrow() {
    let defs =
        "struct R: Drop {fn drop(self: Self) {}} let x: Result<Int, R> = Result.err(new R {});";
    for (body, error) in [
        (
            "let r = match x {ok(n) => new R {}, err(e) => e};",
            "Cannot move borrowed",
        ),
        (
            "let r = match consuming x {ok(n) => new R {}, err(e) => e}; let y = x;",
            "moved",
        ),
    ] {
        assert_error(&format!("{defs} {body}"), error);
    }
}

#[test]
#[cfg(unix)]
fn runtime_traps_do_not_become_result_errors() {
    assert_trap(
        r#"
fn unsafeFirst(items: Array<Int>) -> Result<Int, String> {
    ret Result.ok(items[0]);
}
let empty: Array<Int> = [];
print(match unsafeFirst(empty) {ok(n) => "value", err(e) => "recovered"});
"#,
    );
}

#[test]
#[cfg(unix)]
fn try_propagates_typed_errors_once_and_cleans_up_in_scope_order() {
    let source = r#"
struct Guard: Drop {
    let id: Int;
    fn drop(self: Self) { print("guard \(self.id)"); }
}
struct Ticket: Drop {
    let id: Int;
    fn drop(self: Self) { print("ticket \(self.id)"); }
}
struct Failure: Drop {
    let id: Int;
    fn drop(self: Self) { print("failure \(self.id)"); }
}
fn first(n: Int) -> Result<Ticket, Failure> {
    print("first");
    if n == 0 { ret Result.err(new Failure { id: 20 }); }
    ret Result.ok(new Ticket { id: n });
}
fn second(n: Int) -> Result<Int, Failure> {
    print("second");
    if n == 1 { ret Result.err(new Failure { id: 21 }); }
    ret Result.ok(n + 10);
}
fn run(n: Int) -> Result<Int, Failure> {
    let guard = new Guard { id: 1 };
    let staged = first(n);
    let ticket = try staged;
    if n == 1 {
        let inner = new Guard { id: 2 };
        try second(ticket.id);
    }
    let value: Int = try second(ticket.id);
    ret Result.ok(value);
}
fn observed(n: Int) -> Int {
    ret match run(n) { ok(value) => value, err(error) => error.id };
}
print(observed(0));
print(observed(1));
print(observed(2));
"#;
    let expected = concat!(
        "first\nguard 1\nfailure 20\n20\n",
        "first\nsecond\nguard 2\nticket 1\nguard 1\nfailure 21\n21\n",
        "first\nsecond\nticket 2\nguard 1\n12\n",
    );
    let (dir, _) = project(&[("main.rl", source)]);
    for level in ["none", "speed", "speed_and_size"] {
        for reference in [false, true] {
            let mut args = vec!["main.rl", "-o", "program", "-O", level];
            if reference {
                args.push("--no-mir-opt");
            }
            let run = build_and_run_in(dir.path(), &args, &dir.path().join("program"));
            assert_eq!(
                run.stdout,
                expected.as_bytes(),
                "{level}, reference={reference}"
            );
        }
    }
}

#[test]
#[cfg(unix)]
fn try_propagates_an_identical_generic_error_type() {
    assert_stdout(
        r#"
fn pass<T, E>(consuming input: Result<T, E>) -> Result<T, E> {
    let value = try input;
    ret Result.ok(value);
}
print(match pass(Result.ok::<Int, String>(7)) { ok(n) => n, err(e) => 0 });
print(match pass(Result.err::<Int, String>("error")) { ok(n) => "ok", err(e) => e });
"#,
        "7\nerror\n",
    );
}

#[test]
fn rejects_try_outside_its_type_and_ownership_context() {
    for (source, error) in [
        (
            "let n = try Result.ok::<Int, String>(1);",
            "enclosing function returning Result",
        ),
        (
            "fn plain() -> Int { let n = try Result.ok::<Int, String>(1); ret n; }",
            "known Result return type",
        ),
        (
            "fn invalid() -> Result<Int, String> { let n = try 1; ret Result.ok(n); }",
            "requires a Result operand",
        ),
        (
            "fn invalid() -> Result<Int, String> { let n = try Result.ok::<Int, Bool>(1); ret Result.ok(n); }",
            "requires the same error type",
        ),
        (
            "fn invalid() -> Result<Int, String> { ret Result.ok((try Result.ok::<Int, String>(1)) + 2); }",
            "bind its value first",
        ),
        (
            r#"
        struct R: Drop { fn drop(self: Self) {} }
        fn invalid(input: Result<R, String>) -> Result<Int, String> {
            let n = try input;
            ret Result.ok(1);
        }"#,
            "Cannot move borrowed",
        ),
        (
            r#"
        struct R: Drop { fn drop(self: Self) {} }
        fn invalid() -> Result<Int, String> {
            let input = Result.ok::<R, String>(new R {});
            let n = try input;
            let again = input;
            ret Result.ok(1);
        }"#,
            "Use of moved value",
        ),
    ] {
        assert_error(source, error);
    }
}

#[test]
#[cfg(unix)]
fn try_failure_respects_conditional_moves_and_discards_unused_success() {
    assert_stdout(
        r#"
struct Token: Drop {
    let id: Int;
    fn drop(self: Self) { print("drop \(self.id)"); }
}
fn use(consuming token: Token) { print("use \(token.id)"); }
fn step(succeeds: Bool) -> Result<Token, String> {
    if succeeds { ret Result.ok(new Token { id: 2 }); }
    ret Result.err("error");
}
fn run(moved: Bool, succeeds: Bool) -> Result<Int, String> {
    let token = new Token { id: 1 };
    if moved { use(token); }
    try step(succeeds);
    print("continued");
    ret Result.ok(5);
}
fn observed(moved: Bool, succeeds: Bool) -> String {
    ret match run(moved, succeeds) { ok(value) => value.describe(), err(error) => error };
}
print(observed(true, false));
print(observed(false, false));
print(observed(false, true));
"#,
        "use 1\ndrop 1\nerror\ndrop 1\nerror\ndrop 2\ncontinued\ndrop 1\n5\n",
    );
}
