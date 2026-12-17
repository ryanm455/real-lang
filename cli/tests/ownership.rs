use std::{fs, path::Path, process::Command};

const RESOURCE: &str = r#"
extern fn observe(n: Int);
extern fn release(n: Int);
struct Resource: Drop {
    let id: Int;
    fn drop(self: Resource) -> Nil { release(self.id); }
}
"#;

fn check(source: &str, expected: &str, run: bool) {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("test.rl");
    let binary = dir.path().join("program");
    fs::write(&input, format!("{RESOURCE}\n{source}")).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cli"));
    cmd.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap())
        .arg(input);
    if run {
        cmd.args(["-I", "cli/tests/fixtures/ownership.c", "-o"])
            .arg(&binary);
    } else {
        cmd.arg("--analyze-only");
    }
    let result = cmd.output().unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr);
    if run {
        assert!(result.status.success(), "{stderr}");
        let result = Command::new(binary).output().unwrap();
        assert!(result.status.success());
        assert_eq!(String::from_utf8(result.stdout).unwrap().trim(), expected);
    } else {
        assert_eq!(result.status.code(), Some(1), "{stderr}");
        assert!(stderr.contains(expected), "{stderr}");
    }
}

#[test]
#[cfg(target_os = "linux")]
fn final_use_and_final_declaration() {
    check(
        r#"
fn read() {
    let x = new Resource { id: 1 };
    observe(x.id);
}
fn create() {
    let x = new Resource { id: 2 };
}
read();
create();
"#,
        "read1 drop1 drop2",
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn transfer_and_early_return() {
    check(
        r#"
fn make(early: Bool) -> Resource {
    let outer = new Resource { id: 1 };
    if early {
        let inner = new Resource { id: 2 };
        ret inner;
    }
    ret outer;
}
fn demo() {
    let a = make(true);
    let b = make(false);
    observe(a.id);
    observe(b.id);
}
demo();
"#,
        "drop1 read2 read1 drop1 drop2",
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn shadow_move_borrow_and_replace() {
    check(
        r#"
fn read(x: Resource) { observe(x.id); }
fn demo() {
    let x = new Resource { id: 1 };
    let x = new Resource { id: 2 };
    let mut y = x;
    read(y);
    y = new Resource { id: 3 };
    read(y);
}
demo();
"#,
        "read2 drop2 read3 drop3 drop1",
        true,
    );
}

#[test]
fn use_after_move() {
    check(
        "fn demo() { let x = new Resource { id: 1 }; let y = x; observe(x.id); }",
        "Use of moved value",
        false,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn return_expression_precedes_cleanup_on_both_paths() {
    check(
        r#"
fn inspect(x: Resource) -> Int { observe(x.id); ret x.id; }
fn choose(flag: Bool) -> Int {
    let x = new Resource { id: 4 };
    if flag { ret inspect(x); } else { ret x.id; }
}
observe(choose(true));
observe(choose(false));
"#,
        "read4 drop4 read4 drop4 read4",
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn branch_local_shadow_and_reinitialization() {
    check(
        r#"
fn demo() {
    let mut x = new Resource { id: 1 };
    if true {
        let x = new Resource { id: 2 };
        observe(x.id);
    }
    let y = x;
    x = new Resource { id: 3 };
    observe(x.id);
}
demo();
"#,
        "read2 drop2 read3 drop1 drop3",
        true,
    );
}

#[test]
fn cannot_move_borrowed_parameter() {
    check(
        "fn bad(x: Resource) -> Resource { ret x; }",
        "Cannot move borrowed parameter",
        false,
    );
}

#[test]
fn rejects_conditional_move() {
    check(
        "fn bad(flag: Bool) { let x = new Resource { id: 1 }; if flag { let y = x; } }",
        "moved on only some paths",
        false,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn independent_destructors_and_discarded_results() {
    check(
        r#"
struct Other: Drop {
    let id: Int;
    fn drop(self: Other) -> Nil { observe(self.id); }
}
fn make() -> Resource { ret new Resource { id: 8 }; }
fn demo() {
    let x = new Resource { id: 1 };
    let y = new Other { id: 2 };
    make();
}
demo();
"#,
        "drop8 read2 drop1",
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn reassignment_evaluates_rhs_before_destruction() {
    check(
        r#"
fn next(old: Resource) -> Resource {
    observe(old.id);
    ret new Resource { id: 9 };
}
fn demo() {
    let mut x = new Resource { id: 1 };
    x = next(x);
    x = x;
    observe(x.id);
}
demo();
"#,
        "read1 drop1 read9 drop9",
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn loop_return_exits_both_scopes() {
    check(
        r#"
fn demo(flag: Bool) {
    let outer = new Resource { id: 1 };
    while flag {
        let inner = new Resource { id: 2 };
        ret;
    }
    observe(outer.id);
}
demo(true);
demo(false);
"#,
        "drop2 drop1 read1 drop1",
        true,
    );
}

#[test]
fn double_move() {
    check(
        "fn bad() { let x = new Resource { id: 1 }; let y = x; let z = x; }",
        "Ownership moved here",
        false,
    );
}

#[test]
fn cannot_hide_resource_in_scalar_return() {
    check(
        "fn bad() -> Int { let x = new Resource { id: 1 }; ret x; }",
        "Invalid return type",
        false,
    );
}

#[test]
fn rejects_resource_capture() {
    check(
        "let x = new Resource { id: 1 }; fn bad() { observe(x.id); }",
        "borrowed parameter",
        false,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn shadowed_globals_keep_separate_cleanup() {
    check(
        "let x = new Resource { id: 1 }; observe(x.id); let x = new Resource { id: 2 }; observe(x.id);",
        "read1 read2 drop2 drop1",
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn returned_multi_field_resource_is_dropped_once() {
    check(
        r#"
struct Handle: Drop {
    let live: Bool;
    let id: Int;
    fn drop(self: Self) { if self.live { release(self.id); } }
}
fn make() -> Handle {
    let tmp = new Resource { id: 1 };
    let h = new Handle { live: true, id: 2 };
    ret h;
}
fn run() {
    let a = make();
    let b = a;
    observe(b.id);
}
run();
"#,
        "drop1 read2 drop2",
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn nested_owners_move_and_drop_in_reverse_order() {
    check(
        r#"
struct Group: Drop {
    let a: Resource;
    let rest: (Resource, Resource);
    fn drop(self: Self) { observe(self.a.id); }
}
fn make() -> Group {
    let a = new Resource { id: 1 };
    ret new Group { a: a, rest: (new Resource { id: 2 }, new Resource { id: 3 }) };
}
fn run() { let x = make(); let y = x; observe(y.a.id); }
run();
make();
"#,
        "read1 read1 drop3 drop2 drop1 read1 drop3 drop2 drop1",
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn arrays_consume_and_destroy_owned_elements_in_reverse_order() {
    check(
        r#"
fn run() {
    let a = new Resource { id: 1 };
    let xs = [a, new Resource { id: 2 }];
    let moved = xs;
    observe(moved.len());
}
run();
"#,
        "read2 drop2 drop1",
        true,
    );
}

#[test]
fn arrays_reject_implicit_resource_copies() {
    for expr in ["xs.clone()", "xs[0]", "xs.push(y)"] {
        check(
            &format!(
                "let xs = [new Resource {{ id: 1 }}]; let y = new Resource {{id:2}}; let z = {expr};"
            ),
            "requires copyable elements",
            false,
        );
    }
}

#[test]
#[cfg(target_os = "linux")]
fn element_borrows_relocation_and_replacement_preserve_single_ownership() {
    check(
        r#"
fn read(item: Resource) { observe(item.id); }
fn append<T>(mut xs: Array<T>, consuming item: T) { xs.append(item); }
fn reset(mut xs: Array<Resource>) { xs = [new Resource { id: 5 }]; }
fn run() {
    let mut xs: Array<Resource> = [];
    let a = new Resource { id: 1 };
    append(xs, a);
    xs.append(new Resource { id: 2 });
    read(xs[0]);
    xs.reserve(20);
    xs.append(new Resource { id: 3 });
    xs[1] = new Resource { id: 4 };
    observe(xs[1].id);
    xs[0];
    reset(xs);
    read(xs[0]);
}
run();
"#,
        "read1 drop2 read4 drop3 drop4 drop1 read5 drop5",
        true,
    );
}

#[test]
fn element_borrows_cannot_escape_or_overlap_mutation() {
    for (program, message) in [
        (
            "fn escape(a: Array<Resource>) -> Resource { ret a[0]; }",
            "requires copyable elements",
        ),
        ("fn bad(a: Array<Int>) { a.append(1); }", "immutable"),
        ("let a = [1]; a[0] = 2;", "immutable"),
        (
            "fn bad(mut a: Array<Resource>) -> Array<Resource> { ret a; }",
            "Cannot move borrowed",
        ),
        (
            "fn both(mut a: Int, mut b: Int) {} let mut x = 1; both(x,x);",
            "Overlapping access",
        ),
        (
            "fn both(a: Resource, mut b: Array<Resource>) {} let mut a = [new Resource {id:1}]; both(a[0],a);",
            "Overlapping access",
        ),
        (
            "fn both(mut a: Array<Resource>, b: Resource) {} let mut a = [new Resource {id:1}]; both(a,a[0]);",
            "Overlapping access",
        ),
        (
            "fn both(a: Resource, consuming b: Array<Resource>) {} let a = [new Resource {id:1}]; both(a[0],a);",
            "Overlapping access",
        ),
        (
            "let mut a: Array<Resource> = []; let r = new Resource {id:1}; a.append(r); observe(r.id);",
            "Use of moved",
        ),
        ("let mut a = [1]; a.reserved = 100;", "storage is private"),
        ("let mut a = [1]; a.count = 100;", "storage is private"),
        ("extern { fn bad(mut x: Int); }", "External functions"),
        ("extern fn bad(mut x: Int);", "External functions"),
    ] {
        check(program, message, false);
    }
}

#[test]
#[cfg(target_os = "linux")]
fn unconsumed_parameters_are_released_on_fallthrough_and_explicit_return() {
    check(
        r#"
fn finish(consuming item: Resource, early: Bool) {
    let local = new Resource { id: 3 };
    if early { ret; }
    observe(item.id);
}
finish(new Resource { id: 1 }, true);
finish(new Resource { id: 2 }, false);
"#,
        "drop3 drop1 read2 drop3 drop2",
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn aggregate_copy_evaluates_the_source_once_and_ignores_custom_clone() {
    check(
        r#"
struct Pair {
    let a: String;
    let b: String;
    pub fn clone(self: Self) -> Self { observe(99); ret self; }
}
fn index() -> Int { observe(1); ret 0; }
fn run() {
    let pairs = [new Pair {a:"ab", b:"cde"}];
    let p = pairs[index()];
    let q = p;
    observe(q.a.len());
    observe(p.b.len());
}
run();
"#,
        "read1 read2 read3",
        true,
    );
}

#[test]
fn unique_fields_make_the_enclosing_value_move_only() {
    let setup = r#"
struct Box<T> { let value: T; }
let item = new Resource {id: 1};
let box = new Box {value: ("text", item)};
"#;
    for (body, message) in [
        ("let other = box; let again = box;", "Use of moved value"),
        (
            "let xs = [box]; let copy = xs.clone();",
            "requires copyable elements",
        ),
        (
            "let xs = [box]; let copy = xs[0];",
            "requires copyable elements",
        ),
        (
            "let xs = [box]; let ys = xs; observe(xs.len());",
            "Use of moved value",
        ),
    ] {
        check(&format!("{setup}{body}"), message, false);
    }
    check(
        r#"
struct Unique: Drop {
    let text: String;
    fn drop(self: Self) {}
    pub fn clone(self: Self) -> Self { ret new Unique {text:self.text}; }
}
let a = new Unique {text:"name"};
let b = a;
observe(a.text.len());
"#,
        "Use of moved value",
        false,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn replacement_releases_the_previous_field_and_preserves_the_rest() {
    check(
        r#"
struct Entry { let mut token: Resource; let name: String; }
fn run() {
    let mut entry = new Entry {token:new Resource {id:1}, name:"abc"};
    let saved = entry.name;
    entry.token = new Resource {id:2};
    observe(saved.len());
}
run();
"#,
        "drop1 read3 drop2",
        true,
    );
}

#[test]
fn copyable_bounds_reject_unique_values_and_forward_declared_wrappers() {
    for source in [
        "fn copy<T:Copyable>(x:T)->T {ret x;} let r=new Resource {id:1}; copy(r);",
        "fn f<T:Copyable>() {} f::<Array<Resource>>();",
        "fn f<T:Copyable>() {} f::<(Int,Resource)>();",
        "struct Box<T:Copyable> {let x:T;} fn take(x:Box<Outer>) {} struct Outer {let r: Resource;}",
        "struct Box<T:Copyable> {let x:T;} let b = new Box {x:new Resource {id:1}};",
        "struct Box {pub fn take<T:Copyable>(self:Self, x:T) {}} let b=new Box {}; let r=new Resource{id:1}; b.take(r);",
    ] {
        check(source, "does not conform to protocol Copyable", false);
    }
}

#[test]
#[cfg(target_os = "linux")]
fn generic_transfer_does_not_require_copyability() {
    check(
        "fn pass<T>(consuming x:T)->T {ret x;} let r = pass(new Resource {id:7}); observe(r.id);",
        "read7 drop7",
        true,
    );
}

#[test]
fn associated_copy_bound_rejects_a_unique_array_element() {
    check(
        "fn first<C: Collection<Element: Copyable>>(xs:C) -> C.Element { ret xs[0]; } let items = [new Resource {id:1}]; let r = first(items);",
        "Copyable required by C.Element",
        false,
    );
}
