mod common;
use common::*;

#[test]
#[cfg(target_os = "linux")]
fn loop_jumps_clean_exited_scopes_and_continue_runs_the_for_increment() {
    assert_stdout(
        r#"
struct Resource: Drop {
    let label: String;
    fn drop(self: Resource) { print(self.label); }
}

fn next(i: Int) -> Int {
    print("increment");
    ret i + 1;
}

fn demo() {
    let outer = new Resource { label: "drop function" };
    for let mut i = 0; i < 3; i = next(i) {
        let per_iteration = new Resource { label: "drop body \(i)" };
        while true {
            let inner = new Resource { label: "drop inner" };
            break;
            print("unreachable");
        }
        if i == 0 {
            let branch = new Resource { label: "drop continue arm" };
            continue;
        }
        if i == 2 {
            let branch = new Resource { label: "drop break arm" };
            break;
        }
        print("ordinary iteration");
    }
    let mut n = 0;
    while n < 2 {
        let item = new Resource { label: "drop while \(n)" };
        n = n + 1;
        continue;
    }
    print("after loops");
}
demo();
"#,
        concat!(
            "drop inner\ndrop continue arm\ndrop body 0\nincrement\n",
            "drop inner\nordinary iteration\ndrop body 1\nincrement\n",
            "drop inner\ndrop break arm\ndrop body 2\n",
            "drop while 0\ndrop while 1\nafter loops\ndrop function\n"
        ),
    );
}

#[test]
#[cfg(target_os = "linux")]
fn logical_operators_and_conditional_values_evaluate_only_the_selected_branch() {
    assert_stdout(
        r#"
fn observe(label: String, value: Bool) -> Bool {
    print(label);
    ret value;
}

fn value(label: String) -> String {
    print(label);
    ret label;
}

print(observe("lhs false", false) && observe("unexpected and rhs", true));
print(observe("lhs true", true) || observe("unexpected or rhs", false));
print(observe("and lhs", true) && observe("and rhs", false));
print(observe("or lhs", false) || observe("or rhs", true));
let choice: String = if false { value("unexpected then") } else {
    if true { value("chosen") } else { value("unexpected nested else") }
};
print(choice);
print(if true { 42 } else { 0 });
let empty: Array<Int> = if false { [1] } else { [] };
print(empty.len());
"#,
        concat!(
            "lhs false\nfalse\nlhs true\ntrue\nand lhs\nand rhs\nfalse\nor lhs\nor rhs\ntrue\n",
            "chosen\nchosen\n42\n0\n"
        ),
    );
}

#[test]
fn reports_loop_jumps_without_a_target_and_checks_both_conditional_arms() {
    assert_error("break;", "break outside a loop");
    assert_error("fn bad() { continue; }", "continue outside a loop");
    assert_error(
        "fn bad() { while true { fn nested() { break; } } }",
        "break outside a loop",
    );
    assert_error("let value = if true { 1 } else { false };", "Type mismatch");
    assert_error("let value = if 42 { 1 } else { 0 };", "Type mismatch");
    assert_error("let value = false && 2;", "Type mismatch");
    assert_error(
        r#"
struct Unique: Drop { fn drop(self: Unique) {} }
fn consume(consuming value: Unique) -> Bool { ret true; }
fn demo(flag: Bool) {
    let item = new Unique {};
    let result = flag && consume(item);
    consume(item);
}
"#,
        "moved on only some paths",
    );
}
