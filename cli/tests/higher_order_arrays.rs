mod common;

#[cfg(target_os = "linux")]
#[test]
fn map_filter_and_reduce_preserve_order_and_do_not_visit_empty_arrays() {
    common::assert_stdout(
        r#"
        fn double(n: Int) -> Int { ret n * 2; }
        fn large(n: Int) -> Bool { ret n > 4; }
        fn sum(acc: Int, n: Int) -> Int { ret acc + n; }
        fn never(n: Int) -> Int { print("unexpected"); ret n; }
        fn never_filter(n: Int) -> Bool { print("unexpected"); ret true; }
        fn never_reduce(acc: Int, n: Int) -> Int { print("unexpected"); ret n; }
        let items = [4, 1, 3];
        let matching = items.map(double).filter(large);
        print(matching[0]);
        print(matching[1]);
        print(matching.reduce(1, sum));
        let empty: Array<Int> = [];
        print(empty.map(never).len());
        print(empty.filter(never_filter).len());
        print(empty.reduce(9, never_reduce));
        "#,
        "8\n6\n15\n0\n0\n9\n",
    );
}

#[cfg(target_os = "linux")]
#[test]
fn map_and_reduce_borrow_move_only_input_and_clean_up_across_early_returns() {
    common::assert_stdout(
        r#"
        struct Resource: Drop {
            let n: Int;
            pub fn drop(self: Self) { print("drop \(self.n)"); }
        }
        fn run() -> Int {
            let resources = [new Resource { n: 1 }, new Resource { n: 3 }];
            let mapped = resources.map(fn(x) {
                if x.n > 2 { ret x.n; }
                ret 0;
            });
            print(mapped[0]);
            print(mapped[1]);
            ret resources.reduce(5, fn(n, x) { ret n + x.n; });
        }
        print(run());
        "#,
        "0\n3\ndrop 3\ndrop 1\n9\n",
    );
}

#[test]
fn filter_requires_copyable_retained_elements() {
    common::assert_error(
        r#"
        struct Resource: Drop {
            let n: Int;
            pub fn drop(self: Self) {}
        }
        fn keep(x: Resource) -> Bool { ret true; }
        let resources = [new Resource { n: 1 }];
        let rejected = resources.filter(keep);
        "#,
        "Field not found in struct Array<Resource>: filter",
    );
}

#[cfg(target_os = "linux")]
#[test]
fn captured_callbacks_work_through_all_three_higher_order_operations() {
    common::assert_stdout(
        r#"
        fn run(multiplier: Int) -> Int {
            let numbers = [1, 2, 3];
            let weighted = numbers.map(fn(value) { ret value * multiplier; });
            let selected = weighted.filter(fn(value) { ret value > multiplier; });
            ret selected.reduce(0, fn(acc, value) { ret acc + value; });
        }
        print(run(4));
        "#,
        "20\n",
    );
}

#[cfg(target_os = "linux")]
#[test]
fn map_infers_a_different_result_and_honours_expected_and_explicit_types() {
    common::assert_stdout(
        r#"
        let numbers = [4, 7];
        let descriptions = numbers.map(fn(n) { ret "n=\(n)"; });
        print(descriptions[1]);
        let padded: Array<Array<Int>> = numbers.map(fn(n) { ret []; });
        let explicit = numbers.map::<Array<Int>>(fn(n) { ret []; });
        print(padded[0].len() + explicit[0].len());
        "#,
        "n=7\n0\n",
    );
}

#[test]
fn inferred_result_rejects_incompatible_return_paths() {
    common::assert_error(
        r#"
        let values = [1];
        let mismatch = values.map(fn(n) {
            if n > 0 { ret "text"; }
            ret n;
        });
        "#,
        "Invalid return type",
    );
}
