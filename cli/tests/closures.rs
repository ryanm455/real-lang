mod common;

#[cfg(target_os = "linux")]
#[test]
fn closures_capture_owned_snapshots_and_infer_from_context() {
    common::assert_stdout(
        r#"
        fn make(name: String) -> fn(Int) -> String {
            ret fn(index) { ret "\(name): \(index)"; };
        }
        fn apply(f: fn(Int) -> Int, value: Int) -> Int { ret f(value); }
        fn snapshot_value() -> Int {
            let mut original = 5;
            let snapshot: fn() -> Int = fn() { ret original; };
            original = 7;
            ret snapshot();
        }
        let f = make("Zoë");
        let g = f;
        print(f(1));
        print(g(2));
        print("\(snapshot_value())");
        print("\(apply(fn(value) { ret value + 3; }, 6))");
        "#,
        "Zoë: 1\nZoë: 2\n5\n9\n",
    );
}

#[cfg(target_os = "linux")]
#[test]
fn nested_closures_and_aggregate_indirect_results_keep_capture_storage_alive() {
    common::assert_stdout(
        r#"
        fn make(x: Int) -> fn(Int) -> fn() -> (Int, Int) {
            ret fn(y) { ret fn() { ret (x, y); }; };
        }
        fn via_helper(x: Int) -> fn() -> Int {
            fn helper() -> Int { ret x + 1; }
            ret fn() { ret helper(); };
        }
        let f = make(4)(9);
        let output = f();
        print("\(output.0)");
        print("\(output.1)");
        print(via_helper(20)());
        "#,
        "4\n9\n21\n",
    );
}

#[cfg(target_os = "linux")]
#[test]
fn separate_generic_instantiations_keep_distinct_capture_layouts() {
    common::assert_stdout(
        r#"
        fn defer<T: Copyable>(value: T) -> fn() -> T {
            ret fn() { ret value; };
        }
        let as_number = defer(3);
        let as_text = defer("two");
        print("\(as_number())");
        print(as_text());
        "#,
        "3\ntwo\n",
    );
}

#[test]
fn closures_reject_untyped_parameters_and_move_only_captures() {
    common::assert_error(
        "let f = fn(x) { ret x; };",
        "Cannot infer closure parameters without an expected fn type",
    );
    // A closure returned from its creator may not retain a borrowed
    // resource, or move a unique captured resource into its result.
    for illegal in [
        "fn escape(r: Resource) -> fn() -> Int { ret fn() { ret r.n; }; }",
        "fn move_capture(consuming r: Resource) -> fn() -> Resource { ret fn() { ret r; }; }",
    ] {
        common::assert_compile_error(
            &format!(
                "struct Resource: Drop {{ let n: Int; pub fn drop(self: Self) {{}} }}\n{illegal}"
            ),
            "borrowed resources cannot escape",
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn capture_buffers_release_exactly_once_on_early_return_and_temporary_calls() {
    common::assert_allocations(
        r#"
        fn take_snapshot(value: String) -> fn() -> String {
            ret fn() { ret value; };
        }
        fn trial() {
            let value = "capture";
            let f = take_snapshot(value);
            counts(2, 0);
            if true {
                let copy = f;
                ret;
            }
        }
        trial();
        counts(2, 2);

        fn make(n: Int) -> fn(Int) -> Int {
            ret fn(x) { ret x + n; };
        }
        let answer = make(5)(9);
        counts(3, 3);

        struct Token: Drop {
            let payload: String;
            pub fn drop(self: Self) {}
        }
        fn use_token(consuming token: Token) -> Bool { ret true; }

        fn conditional_capture(value: String) -> fn(Bool) -> String {
            ret fn(flag) {
                let token = new Token { payload: "resource" };
                let used = flag && use_token(token);
                ret value;
            };
        }
        fn run_callbacks() -> String {
            let f = conditional_capture("captured");
            let copy = f;
            counts(5, 3);
            let first = f(true);
            counts(6, 4);
            let second = copy(false);
            counts(7, 5);
            ret second;
        }
        fn observe_result() {
            let output = run_callbacks();
            counts(7, 6);
            print(output);
        }
        observe_result();
        counts(7, 7);
    "#,
        b"captured\n",
    );
}

#[cfg(target_os = "linux")]
#[test]
fn captures_used_only_in_else_and_local_helpers_are_preserved() {
    common::assert_stdout(
        r#"
        fn make(value: Int) -> fn(Bool) -> Int {
            ret fn(flag) {
                if flag { ret 0; }
                else { ret value; }
            };
        }
        fn make_with_helper(value: Int) -> fn() -> Int {
            ret fn() {
                fn helper() -> Int { ret value + 1; }
                ret helper();
            };
        }
        let callback = make(42);
        print("\(callback(true))");
        print("\(callback(false))");
        print("\(make_with_helper(8)())");
        "#,
        "0\n42\n9\n",
    );
}

#[cfg(target_os = "linux")]
#[test]
fn returned_closures_can_capture_their_match_arm_payload() {
    common::assert_stdout(
        r#"
        fn make(v: Int?) -> fn() -> Int {
            ret match v {
                some(n) => fn() -> Int { ret n; },
                none => fn() -> Int { ret 0; }
            };
        }
        fn take(v: String?) -> fn() -> String {
            ret match consuming v {
                some(text) => fn() -> String { ret text; },
                none => fn() -> String { ret "empty"; }
            };
        }
        let captured = make(Optional.some(17));
        let empty = make(Optional.none());
        print("\(captured())");
        print("\(empty())");
        let saved = take(Optional.some("owned"));
        print(saved());
        "#,
        "17\n0\nowned\n",
    );
}
