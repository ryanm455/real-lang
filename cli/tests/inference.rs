use std::{fs, path::Path, process::Command};

fn check(source: &str, expected_error: Option<&str>, native: bool) {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("inference.rl");
    let binary = dir.path().join("test");
    fs::write(&input, source).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cli"));
    cmd.current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap())
        .arg(input);
    if native {
        cmd.args(["-I", "cli/tests/fixtures/check.c", "-o"])
            .arg(&binary);
    } else {
        cmd.arg("--analyze-only");
    }
    let output = cmd.output().unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    if let Some(message) = expected_error {
        assert_eq!(output.status.code(), Some(1), "{errors}");
        assert!(errors.contains(message), "{errors}");
    } else {
        assert!(output.status.success(), "{errors}");
        if native {
            assert!(Command::new(binary).status().unwrap().success());
        }
    }
}

#[test]
fn checks_returns_including_nested_branches() {
    for source in [
        "fn bad() -> Int { ret true; }",
        "fn bad() -> Int { ret; }",
        "fn bad() { ret 1; }",
        "fn bad(flag: Bool) -> Int { if flag { ret 2; } else { ret false; } }",
        "fn bad() -> (Int, Bool) { ret (true, 2); }",
    ] {
        check(source, Some("Invalid return type"), false);
    }
    check(
        "fn bad(flag: Bool) -> Int { if flag { ret 1; } }",
        Some("Missing return"),
        false,
    );
}

#[test]
fn rejects_wrong_field_and_method_argument_types() {
    let def = "struct S { let n: Int; pub fn f(self: S, b: Bool) -> Int { ret self.n; } }";
    for body in [
        "let s = new S { n: false };",
        "let s = new S { n: 1 }; s.f(2);",
    ] {
        check(&format!("{def} {body}"), Some("Type mismatch"), false);
    }
}

#[test]
#[cfg(target_os = "linux")]
fn operator_result_and_method_receiver() {
    check(
        r#"
extern fn check(n: Int, b: Bool);
struct Count {
    let n: Int;
    pub fn plus(self: Count, amount: Int) -> Int { ret self.n + amount; }
    pub fn ==(self: Count, other: Count) -> Bool { ret true; }
}
let count = new Count { n: 42 };
let equal = count == count;
check(count.plus(1), equal);
"#,
        None,
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn contextual_literals_call_the_declared_initializer() {
    check(
        r#"
extern fn check(n: Int, b: Bool);
struct Offset: ExpressibleByIntegerLiteral {
    let adjusted: Int;
    pub fn init(n: Int) -> Offset {
        ret new Offset { adjusted: n + 1 };
    }
}
struct Box<T> { let item: T; }
fn take(x: Offset) -> Int { ret x.adjusted; }
fn make() -> Offset { ret 42; }
let n = make();
check(n.adjusted, true);
check(take(42), true == true);
let boxed: Box<Offset> = new Box { item: 42 };
check(boxed.item.adjusted, true);
"#,
        None,
        true,
    );
}

#[test]
fn inferred_generic_struct() {
    check(
        "struct Box<T> { let item: T; } let x = new Box { item: 1 }; let y: Box<Int> = x; let n: Int = y.item;",
        None,
        false,
    );
}

#[test]
fn rejects_incompatible_implicit_conversions() {
    for source in [
        "let b: Bool = 1;",
        "let x = true; let y: Int = x;",
        "let n = 1; let b: Bool = n;",
        "let a = !1;",
        "let a = -true;",
        "let mut a = 1; a = false;",
        "let x = 1 + true;",
    ] {
        check(source, Some("Type mismatch"), false);
    }
}

#[test]
#[cfg(target_os = "linux")]
fn unary_inference_and_nil_call_return() {
    check(
        r#"
extern fn check(n: Int, b: Bool);
fn run() {
    let flag = !false;
    let delta = -1;
    ret check(44 + delta, flag);
}
run();
"#,
        None,
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn inferred_and_contextual_constructors() {
    check(
        r#"
extern fn check(n: Int, b: Bool);
struct Box<T> { let item: T; }
fn take(b: Box<Bool>) -> Bool { ret b.item; }
fn make() -> Box<Int> { ret new Box { item: 43 }; }
let a = new Box { item: 43 };
let b: Box<Bool> = new Box { item: true };
let c = make();
check(a.item, take(new Box { item: true }));
check(c.item, b.item);
"#,
        None,
        true,
    );
}

#[test]
fn repeated_type_parameter_must_agree() {
    check(
        "struct Pair<T> { let x: T; let y: T; } let p = new Pair { x: true, y: 42 };",
        Some("Type mismatch"),
        false,
    );
    check(
        "struct Phantom<T> { let id: Int; } let p = new Phantom { id: 1 };",
        Some("Cannot infer type"),
        false,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn generic_calls_share_specializations_and_recurse() {
    check(
        r#"
extern fn check(n: Int, b: Bool);
fn pick<T: Copyable>(x: T, stop: Bool) -> T {
    if stop { ret x; }
    ret pick(x, true);
}
check(id(43), id::<Bool>(true));
check(pick(id::<Int>(43), false), id(true));
fn id<T: Copyable>(x: T) -> T { ret x; }
"#,
        None,
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn constrained_calls_and_nested_inference() {
    check(
        r#"
extern fn check(n: Int, b: Bool);
protocol Read { fn read(self: Self) -> Int; }
struct Box<T: Read> { let item: T; }
fn read<T: Read>(value: T) -> Int { ret value.read(); }
fn unbox<T: Read + Copyable>(box: Box<T>) -> T { ret box.item; }
fn run() {
    let box = new Box { item: new Sample { n: 43 } };
    check(read(unbox(box)), true);
}
struct Sample: Read {
    let n: Int;
    pub fn read(self: Sample) -> Int { ret self.n; }
}
run();
"#,
        None,
        true,
    );
}

#[test]
fn bounds_require_declared_conformance() {
    let source = r#"
protocol Read { fn read(self: Self) -> Int; }
struct Sample { pub fn read(self: Sample) -> Int { ret 43; } }
fn read<T: Read>(x: T) -> Int { ret x.read(); }
struct Box<T: Read> { let item: T; }
let s = new Sample {};
"#;
    for call in [
        "read(s);",
        "read::<Sample>(s);",
        "let b = new Box { item: s };",
    ] {
        check(
            &format!("{source} {call}"),
            Some("does not conform to protocol Read"),
            false,
        );
    }
}

#[test]
fn generic_call_diagnostics() {
    check(
        "fn bad<T: Missing>(x: T) {}",
        Some("Given protocol was not found"),
        false,
    );
    check("fn f<T>() {} f();", Some("Cannot infer type"), false);
    check(
        "fn f<T>(a: T, b: T) {} f(true, 1);",
        Some("Type mismatch"),
        false,
    );
    check(
        "fn f<T: ExpressibleByIntegerLiteral>(x: T) {} f(true);",
        Some("does not conform"),
        false,
    );
}

#[test]
fn generic_declarations_and_calls_report_errors() {
    for (source, message) in [
        ("fn bad<T: Int>(x: T) {}", "is not a protocol"),
        ("fn bad<T, T>(x: T) {}", "Duplicate type parameter"),
        (
            "fn id<T>(x: T) -> T { ret x; } let f = id;",
            "requires a direct call",
        ),
        ("fn f<T>(x: T) {} f::<Int, Bool>(1);", "expected 1, found 2"),
        ("fn f<T>(x: T) {} f::<Int>(true);", "Type mismatch"),
        (
            "fn f<T>(x: T) -> T { ret true; } f(1);",
            "Invalid return type",
        ),
        (
            "struct Box<T: ExpressibleByIntegerLiteral> { let n: T; } fn f(b: Box<Bool>) {}",
            "does not conform",
        ),
    ] {
        check(source, Some(message), false);
    }
}

#[test]
#[cfg(target_os = "linux")]
fn inference_uses_typed_arguments_and_expected_results() {
    check(
        r#"
extern fn check(n: Int, b: Bool);
struct Offset: ExpressibleByIntegerLiteral {
    let adjusted: Int;
    pub fn init(n: Int) -> Offset {
        ret new Offset { adjusted: n + 1 };
    }
}
fn id<T: Copyable>(x: T) -> T { ret x; }
fn first<T: Copyable>(a: T, b: T) -> T { ret a; }
fn second<A, B: Copyable>(a: A, b: B) -> B { ret b; }
let a: Offset = id(42);
let b = first(42, a);
let flag = second(43, true);
check(a.adjusted, flag);
check(b.adjusted, true);
"#,
        None,
        true,
    );
}

#[test]
fn unused_generic_functions_are_type_checked() {
    for (body, error) in [
        ("ret true;", "Invalid return type"),
        ("ret missing;", "Undeclared variable"),
        ("if true { ret x; }", "Missing return"),
        ("ret x.extra();", "no declared requirement for `extra`"),
        ("ret x + x;", "no declared requirement for `+`"),
    ] {
        check(
            &format!("fn bad<T>(x: T) -> T {{ {body} }}"),
            Some(error),
            false,
        );
    }
    check(
        "fn f<T>(x: Missing) {}",
        Some("Invalid type: Missing"),
        false,
    );
}

#[test]
fn concrete_arguments_cannot_supply_undeclared_requirements() {
    check(
        "fn add<T>(x: T) -> T { ret x + x; } add(42);",
        Some("no declared requirement for `+`"),
        false,
    );
    check(
        r#"
protocol Read { fn read(self: Self) -> Int; }
struct Sample: Read {
    let n: Int;
    pub fn read(self: Sample) -> Int { ret self.n; }
}
fn read<T: Read>(x: T) -> Int { ret x.n; }
read(new Sample { n: 43 });
"#,
        Some("no declared requirement for `n`"),
        false,
    );
}

#[test]
fn checking_generic_calls_requires_proof_of_the_bound() {
    let source = r#"
fn read<T: Read>(x: T) -> Int { ret x.read(); }
protocol Read { fn read(self: Self) -> Int; }
struct Box<T: Read> { let item: T; }
"#;
    for invalid in [
        "fn forward<U>(x: U) -> Int { ret read(x); }",
        "fn forward<U>(x: U) -> Int { ret read::<U>(x); }",
        "fn unwrap<U>(x: Box<U>) -> U { ret x.item; }",
    ] {
        check(
            &format!("{source} {invalid}"),
            Some("does not conform to protocol Read"),
            false,
        );
    }
    check(
        &format!("{source} fn forward<U: Read>(x: Box<U>) -> Int {{ ret read(x.item); }}"),
        None,
        false,
    );
}

#[test]
fn protocol_self_is_local_to_each_type_parameter() {
    let source = "protocol Combine { fn combine(self: Self, other: Self) -> Self; }";
    check(
        &format!(
            "{source} fn bad<T: Combine, U: Combine>(x: T, y: U) -> T {{ ret x.combine(y); }}"
        ),
        Some("Type mismatch"),
        false,
    );
    check(
        &format!(
            "{source} fn ok<T: Combine, U: Combine>(x: T, y: U) -> T {{ y.combine(y); ret x.combine(x); }}"
        ),
        None,
        false,
    );
}

#[cfg(target_os = "linux")]
#[test]
fn declared_operators_and_contextual_literals_specialize_natively() {
    check(
        r#"
extern fn check(n: Int, b: Bool);
protocol Add { fn +(self: Self, other: Self) -> Self; }
struct Count: Add {
    let n: Int;
    pub fn +(self: Count, other: Count) -> Count {
        ret new Count { n: self.n + other.n };
    }
}
fn add<T: Add>(x: T, y: T) -> T { ret x + y; }
fn flag<T: ExpressibleByBooleanLiteral>() -> T { ret true; }
let c = add(new Count { n: 42 }, new Count { n: 1 });
check(c.n, flag());
"#,
        None,
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn collection_subscript_returns_the_specialized_element() {
    let source = include_str!("../../examples/collection.rl");
    check(
        &format!(
            r#"{source}
extern fn check(n: Int, b: Bool);
let n: Constant<Int>.Element = number;
let b: Constant<Bool>.Element = flags[1];
check(n, b);
check(numbers[0], flag);
"#
        ),
        None,
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn method_type_arguments_extend_the_receiver_arguments() {
    check(
        r#"
extern fn check(n: Int, b: Bool);
struct Box<T: Copyable> {
    let item: T;
    type Element = T;
    pub fn replace<U: Copyable>(self: Self, value: U) -> Box<U> {
        ret new Box { item: value };
    }
    pub fn keep<U: ExpressibleByBooleanLiteral>(self: Box<T>, flag: U) -> Element {
        ret self.item;
    }
}
let x = new Box { item: 43 };
let y = x.replace(true);
let z = y.replace::<Int>(43);
check(z.keep(true), y.item);
check(x.keep::<Bool>(false), x.replace(true).item);
"#,
        None,
        true,
    );
}

#[test]
fn checks_unused_generic_struct_methods_and_their_bounds() {
    for (member, error) in [
        (
            "fn f(self: Self) -> Int { ret self.x; }",
            "Invalid return type",
        ),
        (
            "fn f(self: Self) -> T { if true { ret self.x; } }",
            "Missing return",
        ),
        (
            "fn f(self: Self) -> T { ret self.x + self.x; }",
            "no declared requirement",
        ),
        (
            "fn f<U>(self: Self, y: U) -> T { ret y; }",
            "Invalid return type",
        ),
        ("fn f(self: Int) {}", "Receiver type must match"),
        ("fn f<U>(self: Int, y: U) {}", "Receiver type must match"),
    ] {
        check(
            &format!("struct Box<T> {{ let x: T; {member} }}"),
            Some(error),
            false,
        );
    }
    check(
        r#"
protocol Read { fn read(self: Self) -> Int; }
struct Box<T: Read> {
    let value: T;
    pub fn get(self: Self) -> Int { ret self.value.read(); }
}
"#,
        None,
        false,
    );
}

#[test]
fn enforces_method_bounds_at_the_call_site() {
    let source = r#"
struct Box<T: Copyable> {
    let value: T;
    pub fn keep<U: ExpressibleByBooleanLiteral>(self: Self, flag: U) -> T { ret self.value; }
}
let x = new Box { value: 43 };
"#;
    for call in ["x.keep(1);", "x.keep::<Int>(1);"] {
        check(
            &format!("{source} {call}"),
            Some("does not conform to protocol ExpressibleByBooleanLiteral"),
            false,
        );
    }
}

#[test]
fn associated_types_are_required_unique_and_scoped_to_the_receiver() {
    for (source, error) in [
        (
            "struct S<T>: Collection { let item: T; pub fn [](self: Self, i: Int) -> T { ret self.item; } }",
            "missing associated type Element",
        ),
        (
            "struct S<T>: Collection { type Element = Bool; let item: T; pub fn [](self: Self, i: Int) -> T { ret self.item; } }",
            "Type mismatch",
        ),
        (
            "protocol P { type Item; type Item; }",
            "Duplicate associated type",
        ),
        (
            "struct S { type Item = Int; type Item = Bool; }",
            "Duplicate associated type",
        ),
        (
            "struct S { type X = Y; type Y = X; }",
            "Cyclic type definition",
        ),
        (
            "fn f<C: Collection>(x: C) -> Int { ret x[0]; }",
            "Invalid return type",
        ),
        (
            "fn f<C: Collection, D: Collection>(x: C, y: D) -> C.Element { ret y[0]; }",
            "Invalid return type",
        ),
        (
            "fn f<C: Collection>(x: C) -> C.Element { ret x[true]; }",
            "Type mismatch",
        ),
        (
            "fn f<C: Collection>(x: C) -> C.Unknown { ret x[0]; }",
            "C.Unknown",
        ),
    ] {
        check(source, Some(error), false);
    }
}

#[test]
fn associated_types_resolve_before_method_bodies_and_signatures() {
    check(
        r#"
protocol Source { type Item; fn get(self: Self) -> Self.Item; }
fn take(x: Example) -> Example.Item { ret x.get(); }
struct Example: Source {
    pub fn get(self: Self) -> Item { let a: Self.Item = self.x; ret a; }
    let x: Item;
    type Item = Int;
}
let n: Int = take(new Example { x: 43 });
"#,
        None,
        false,
    );
}

#[cfg(target_os = "linux")]
#[test]
fn generic_pairs_survive_calls_and_copy_by_value() {
    let source = include_str!("../../examples/pair.rl");
    check(
        &format!(
            r#"{source}
extern fn check(n: Int, b: Bool);
check(q.left, q.right);
check(p.left + 1, p.right);
check(r.right, r.left);
check(make(43).left, q.right);
"#
        ),
        None,
        true,
    );
}

#[cfg(target_os = "linux")]
#[test]
fn nested_record_and_tuple_storage_is_independent() {
    check(
        r#"
extern fn check(n: Int, b: Bool);
struct Row { let ready: Bool; let mut n: Int; let last: Bool; }
struct Outer { let mut row: Row; let other: Row; }
fn tuple(x: Outer) -> (Int, Bool) { ret (x.row.n, x.other.last); }
fn make() -> Outer {
    let a = new Row { n: 42, last: true, ready: false };
    ret new Outer { row: a, other: a };
}
let mut original = make();
let mut copy = original;
copy.row.n = 43;
let result = tuple(copy);
check(result.0, result.1);
check(original.row.n + 1, !original.row.ready);
original = copy;
copy.row = make().row;
check(original.row.n, original.row.last);
check(copy.row.n + 1, copy.other.last);
"#,
        None,
        true,
    );
}

#[test]
fn field_writes_require_a_mutable_path() {
    let def = "struct R { let mut i: Int; let b: Bool; }";
    for (body, error) in [
        (
            "let r = new R { i: 1, b: true }; r.i = 2;",
            "immutable variable",
        ),
        (
            "let mut r = new R { i: 1, b: true }; r.b = false;",
            "immutable field",
        ),
        ("fn update(r: R) { r.i = 1; }", "immutable variable"),
    ] {
        check(&format!("{def} {body}"), Some(error), false);
    }
}

#[test]
fn rejects_infinite_layout_and_unsupported_foreign_aggregates() {
    for (program, error) in [
        ("struct R { let x: R; } fn f(x: R) {}", "infinite size"),
        (
            "struct R { let x: R; let label: String; } fn f(x: R) {}",
            "infinite size",
        ),
        (
            "struct R { let x: Int; let y: Int; let z: Int; } extern fn f(x: R);",
            "extern signatures",
        ),
        (
            "extern fn f() -> (Int, String);",
            "ownership or destructors",
        ),
        ("extern fn f(x: Optional<Int>);", "tagged enum layout"),
        (
            "extern fn f(a:Int,b:Int,c:Int,d:Int,e:Int,g:Int,x:(Int,Int));",
            "extern signatures",
        ),
    ] {
        check(program, Some(error), true);
    }
}

#[test]
#[cfg(target_os = "linux")]
fn array_storage_survives_growth_cloning_and_returns() {
    let source = include_str!("../../examples/array.rl");
    check(
        &format!(
            r#"{source}
extern fn check(n: Int, flag: Bool);
check(answer, enabled);
check(values[0]+2, values.len()==2);
struct Pair {{let flag: Bool; let n: Int;}}
let pairs = [new Pair {{flag:true,n:43}}];
let more = pairs.push(new Pair {{flag:false,n:42}});
let first = more[0];
let last = more[1];
check(first.n, first.flag);
check(last.n+1, !last.flag);
fn grow() {{
    let mut a: Array<Int> = [];
    let mut i = 0;
    while i < 44 {{
        a = a.push(i);
        i = i + 1;
    }}
    let b = a.clone();
    a = [];
    check(b[43], a.len() == 0);
}}
grow();
"#
        ),
        None,
        true,
    );
}

#[test]
fn array_literals_require_a_consistent_element_type_and_private_storage() {
    for (source, message) in [
        ("let x = [];", "Cannot infer type"),
        ("let x = [1,true];", "Type mismatch"),
        ("let x: Array<Bool> = [1];", "Type mismatch"),
        ("let a = [1]; let b = a.storage;", "storage is private"),
        (
            "let p = Builtin.allocate::<Int>(4);",
            "private to the standard library",
        ),
        (
            "let a = new Array::<Int> { count: 0 };",
            "Use an array literal",
        ),
    ] {
        check(source, Some(message), false);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn string_clones_preserve_utf8_and_escaped_bytes() {
    check(
        r#"
extern fn check(n: Int, b: Bool);
fn make() -> String { let s = "+é\n"; ret s.clone(); }
let text = make();
check(text.byte(0),text.len()==4);
check(text.byte(0),text.byte(1)==195);
check(text.byte(0),text.byte(3)==10);
let empty = "";
check(43,empty.len()==0);
let strings = [text,empty];
check(43,strings.len()==2);
check(43,sizeOf::<(Bool, Int, Bool)>() == 24);
"#,
        None,
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn mutation_reuses_capacity_and_preserves_independent_clones() {
    check(
        r#"
extern fn check(n: Int, b: Bool);
struct Counter { let mut value: Int; pub fn bump(mut self: Self) { self.value = self.value + 1; } }
fn increment(mut n: Int) -> Int { n = n + 1; ret n; }
fn run() {
    let mut counter = new Counter {value: 41};
    counter.bump();
    let result = increment(counter.value);
    check(counter.value, result == 43);
    let mut xs: Array<Int> = [];
    let mut i = 0;
    while i < 1000 { xs.append(i); i = i + 1; }
    let original = xs.clone();
    xs[0] = xs[42] + 1;
    xs.append(xs[0]);
    check(xs[1000], xs.capacity() == 1024);
    check(original[43], original[0] == 0);
    xs.reserve(2000);
    xs.reserve(10);
    check(xs[0],xs.capacity() == 2000);
    let mut words = ["Hello"];
    words.append(words[0].clone());
    words[0] = "Hi";
    check(words[0].len()+41,words[1].len()==5);
}
run();
"#,
        None,
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn copied_buffers_preserve_value_semantics_for_nested_arrays_and_strings() {
    check(
        r#"
extern fn check(n:Int,ok:Bool);
fn copy<T: Copyable>(xs: T) -> T { ret xs; }
fn strings() {
    let mut xs = ["first", "second"];
    xs.reserve(8);
    let mut ys = xs;
    let s = ys[1];
    ys[0] = "changed";
    xs.append(s);
    check(ys[0].len()+36, xs[0].len()==5);
    check(xs[2].len()+37,ys.len()==2);
    let zs = xs.push(s);
    check(zs[3].len()+37,xs.len()==3);
}
fn nested() {
    let mut a = [[41],[42]];
    let mut b = copy(a);
    let mut x = b[0];
    x.append(43);
    b[0] = x;
    a[1] = [7];
    check(b[0][1],a[0].len()==1);
    check(b[1][0]+1,a[1][0]==7);
}
strings();
nested();
"#,
        None,
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn copies_survive_empty_buffers_self_assignment_and_aliased_replacement() {
    check(
        r#"
extern fn check(n: Int, ok: Bool);
fn run() {
    let mut a: Array<Int> = [];
    let mut b = a;
    a.append(43);
    check(a[0], b.len() == 0);
    b = a;
    b = b;
    b[0] = 11;
    check(a[0], b[0] == 11);
    let mut xs = [a, b];
    let original = xs;
    xs[0] = xs[1];
    xs.append(xs[0]);
    check(original[0][0], xs[2][0] == 11);
}
run();
"#,
        None,
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn managed_fields_copy_through_generic_calls_tuples_and_array_detachment() {
    check(
        r#"
extern fn check(n: Int, flag: Bool);
struct Box<T> {
    let mut value: T;
}
struct Row {
    let enabled: Bool;
    let mut name: String;
    let mut values: Array<Int>;
}
fn duplicate<T: Copyable>(x: T) -> T { ret x; }
fn make() -> Row {
    let a = new Row { enabled:true, name:"first", values:[43] };
    let mut b = duplicate(a);
    b.values[0] = 7;
    b.name = "changed";
    check(a.values[0], a.name.len()==5);
    let box = new Box {value:b};
    let mut copy = box;
    copy.value.values.append(43);
    copy.value.name = a.name;
    check(copy.value.values[1],box.value.name.len()==7);
    ret copy.value;
}
fn run() {
    let original = make();
    let mut rows = [original, original];
    let saved = rows;
    rows[0] = rows[1];
    let mut x = rows[0];
    x.name = "new";
    x.values[1] = 1;
    rows[0] = x;
    check(saved[0].values[1], rows[0].name.len()==3);
    check(rows[1].values[1],original.name.len()==5);
    let t = (true, original, "more");
    let second = duplicate(t);
    let list = [t, second];
    let mut another = list;
    another[0] = another[1];
    check(another.len()+41,list.len()==2);
}
run();
"#,
        None,
        true,
    );
}

#[test]
fn builtins_are_private_even_in_unused_declarations() {
    for source in [
        "fn f(value: Builtin.Int64) {}",
        "extern fn raw() -> Builtin.RawPointer;",
        "fn unused<T>() { Builtin.int64_add(1, 2); }",
        "fn f() { let x = Builtin; }",
        "extern fn Builtin_int64_add(a: Int, b: Int) -> Int;",
        "struct Builtin {}",
        "let x = sizeOf::<Builtin.Bool>();",
        "let n = 1; let raw = n.value;",
        "let b = true; let raw = b.value;",
        "let s = \"hello\"; let raw = s.bytes;",
    ] {
        check(source, Some("private to the standard library"), false);
    }
    check(
        "fn f(x: String.Storage) {}",
        Some("String storage is private"),
        false,
    );
    check(
        "let text = \"Builtin.RawPointer\"; // Builtin.Int64",
        None,
        false,
    );
}

#[test]
fn generic_bodies_must_prove_each_copy_even_without_callers() {
    for source in [
        "fn invalid<T>(x: T) -> T { ret x; }",
        "fn invalid<T>(x: T) -> T { ret x; } invalid(1);",
        "fn invalid<T>(x: Array<T>) -> T { ret x[0]; }",
        "fn invalid<T>(x: T) { let pair = (x, x); }",
        "struct Box<T> { let item:T; pub fn get(self:Self) -> T { ret self.item; } }",
        "fn copy<T: Copyable>(x:T) -> T { ret x; } fn invalid<U>(x:U) -> U {ret copy(x);}",
        "protocol Read { fn read(self:Self) -> Int; } fn invalid<T:Read>(x:T)->T {ret x;}",
    ] {
        check(source, Some("Copyable"), false);
    }
    check("fn transfer<T>(consuming x:T)->T { ret x; }", None, false);
    check(
        "fn bad<T: Copyable + Copyable>() {}",
        Some("Duplicate bound"),
        false,
    );
    check(
        "struct Forged: Copyable {}",
        Some("Copyable is inferred"),
        false,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn copyable_bounds_support_composition_and_structural_values() {
    let source = include_str!("../../examples/copyable.rl");
    check(
        &format!(
            r#"{source}
extern fn check(n: Int, ok: Bool);
struct Box<T: Copyable> {{
    let item: T;
    pub fn get(self: Self) -> T {{ ret self.item; }}
    pub fn other<U: Copyable>(self: Self, x: U) -> U {{ ret x; }}
}}
let b = new Box {{ item: labels }};
let xs = b.get();
let input = (xs, 43);
let pair = duplicate(input);
let copied = b.other(pair);
check(xs[0].len()+38, labels.len()==2);
check(duplicate::<Int>(43), saved.title.len()==5);
"#
        ),
        None,
        true,
    );
}

#[test]
fn multiple_bounds_preserve_each_requirement() {
    let protocols = "protocol A { fn a(self:Self) -> Int; } protocol B { fn b(self:Self) -> Int; }";
    check(
        &format!("{protocols} fn f<T: A + Copyable + B>(x:T)->T {{ let sum=x.a()+x.b(); ret x; }}"),
        None,
        false,
    );
    check(
        &format!("{protocols} protocol C {{fn a(self:Self)->Bool;}} fn f<T:A+C>(x:T) {{}}"),
        Some("Ambiguous requirement"),
        false,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn custom_boolean_literals_use_the_public_bool_type() {
    check(
        r#"
extern fn check(n: Int, ok: Bool);
struct Flag: ExpressibleByBooleanLiteral {
    let enabled: Bool;
    pub fn init(value: Bool) -> Flag { ret new Flag {enabled: !value}; }
}
let flag: Flag = false;
check(43, flag.enabled);
"#,
        None,
        true,
    );
}

#[test]
#[cfg(target_os = "linux")]
fn associated_requirements_follow_forwarding_and_nested_conformance() {
    check(
        &format!(
            r#"{}
extern fn check(n: Int, ok: Bool);
fn first<C: Collection<Element: Copyable>>(xs: C) -> C.Element {{ ret xs[0]; }}
let ints = [43];
check(first(ints), answer == 43);
"#,
            include_str!("../../examples/constraints.rl")
        ),
        None,
        true,
    );
}

#[test]
fn unused_declarations_must_prove_associated_and_conditional_requirements() {
    let defs = r#"
protocol Score { fn score(self: Self) -> Int; }
struct Box<T> {
    let value: T;
    impl Score where T: Score {
        pub fn score(self: Self) -> Int { ret self.value.score(); }
    }
}
fn need<T: Score>(x: T) -> Int { ret x.score(); }
fn first<C: Collection<Element: Copyable>>(xs: C) -> C.Element { ret xs[0]; }
"#;
    for (invalid, expected) in [
        (
            "fn f<C: Collection>(xs:C) -> C.Element { ret xs[0]; }",
            "Copyable",
        ),
        (
            "fn f<C: Collection>(xs:C) -> C.Element { ret first(xs); }",
            "C.Element",
        ),
        (
            "fn f<C: Collection<Missing: Copyable>>(xs:C) {}",
            "Unknown or repeated",
        ),
        ("fn f<C: Collection<Element: Unknown>>(xs:C) {}", "Unknown"),
        (
            "fn f<T>(x: Box<T>) -> Int { ret need(x); }",
            "protocol Score",
        ),
        (
            "fn f(x: Box<Int>) -> Int { ret need(x); }",
            "protocol Score",
        ),
        ("struct Bad<T> {impl Score where T: Score {}}", "score"),
        (
            "struct Bad<T> {impl Drop where T: Score {pub fn drop(self: Self) {}}}",
            "Drop must be unconditional",
        ),
        (
            "struct Bad<T> {impl Score where T: Score {pub fn score<U>(self: Self) -> Int {ret 0;}}}",
            "Conditional methods cannot introduce type parameters",
        ),
        (
            "struct Bad<T> {impl Score where U: Score {}}",
            "Unknown condition",
        ),
        (
            "struct Bad<T> {impl Score where T: Score { pub fn score(self: Self) -> Int { ret false; } }}",
            "Invalid return",
        ),
    ] {
        check(&format!("{defs}\n{invalid}"), Some(expected), false);
    }
}

#[test]
#[cfg(target_os = "linux")]
fn comparison_contracts_and_conditional_equality() {
    check(
        &[
            include_str!("../../examples/comparison.rl"),
            include_str!("fixtures/comparison.rl"),
        ]
        .join("\n"),
        None,
        true,
    );
}

#[test]
fn comparison_requires_witnesses_even_in_unused_generics() {
    for (source, error) in [
        ("struct Missing: Equatable {}", "Missing: =="),
        ("struct Missing: Comparable {}", "Missing: <"),
        ("struct Missing: Describable {}", "Missing: describe"),
        (
            "fn invalid<T>(x: Array<T>) -> Bool { ret x == x; }",
            "Method not found",
        ),
        (
            "struct Plain { let n: Int; } fn same<T: Equatable>(x: T) -> Bool { ret x == x; } let xs = [new Plain { n: 1 }]; same(xs);",
            "Array<Plain> does not conform to protocol Equatable",
        ),
    ] {
        check(source, Some(error), false);
    }
}
