mod common;

#[cfg(target_os = "linux")]
#[test]
fn named_functions_can_be_passed_selected_and_returned() {
    common::assert_stdout(
        r#"
        fn add(x: Int) -> Int { ret x + 1; }
        fn sub(x: Int) -> Int { ret x - 1; }
        fn choose(yes: Bool) -> fn(Int) -> Int {
            ret if yes { add } else { sub };
        }
        fn apply(f: fn(Int) -> Int, x: Int) -> Int { ret f(x); }
        fn passthrough<T: Copyable>(callback: T) -> T { ret callback; }
        let a = passthrough(add);
        let b: fn(Int) -> Int = choose(false);
        print("\(a(6))");
        print("\(apply(b, 3))");
        print("\(choose(true)(4))");
        print("\(apply(add, 8))");
        fn outer() {
            fn local(x: Int) -> Int { ret x + 9; }
            let f = local;
            print("\(f(2))");
        }
        outer();
        "#,
        "7\n2\n5\n9\n11\n",
    );
}

#[cfg(target_os = "linux")]
#[test]
fn indirect_invocation_matches_the_real_aggregate_abi() {
    common::assert_stdout(
        r#"
        fn swap(a: (Int, Int)) -> (Int, Int) { ret (a.1, a.0); }
        fn first<T: Copyable>(f: fn(T) -> (Int, Int), x: T) -> Int {
            let output = f(x);
            ret output.0;
        }
        let answer = first(swap, (3, 9));
        print("\(answer)");
        "#,
        "9\n",
    );
}

#[test]
fn function_values_reject_wrong_shapes_consumption_and_captures() {
    common::assert_error(
        "fn f(x: Int) -> Int { ret x; } let g: fn(Bool) -> Int = f;",
        "expected fn(Bool) -> Int, found fn(Int) -> Int",
    );
    common::assert_error(
        "fn f(consuming x: Int) -> Int { ret x; } let g = f;",
        "Function values require borrowed parameters and an owned result",
    );
    common::assert_compile_error(
        "fn outer() { let x = 5; fn inner() -> Int { ret x; } let f = inner; }",
        "Capturing functions cannot be used as function values yet",
    );
}
