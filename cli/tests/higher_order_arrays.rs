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
        let matching = filter(map(items, double), large);
        print(matching[0]);
        print(matching[1]);
        print(reduce(matching, 1, sum));
        let empty: Array<Int> = [];
        print(map(empty, never).len());
        print(filter(empty, never_filter).len());
        print(reduce(empty, 9, never_reduce));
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
        fn read(x: Resource) -> Int {
            if x.n > 2 { ret x.n; }
            ret 0;
        }
        fn sum(n: Int, x: Resource) -> Int { ret n + x.n; }
        fn run() -> Int {
            let resources = [new Resource { n: 1 }, new Resource { n: 3 }];
            let mapped = map(resources, read);
            print(mapped[0]);
            print(mapped[1]);
            ret reduce(resources, 5, sum);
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
        let rejected = filter(resources, keep);
        "#,
        "Copyable",
    );
}

#[cfg(target_os = "linux")]
#[test]
fn captured_callbacks_work_through_all_three_higher_order_operations() {
    common::assert_stdout(
        r#"
        fn run(multiplier: Int) -> Int {
            let numbers = [1, 2, 3];
            let weighted = map(numbers, fn(value: Int) -> Int { ret value * multiplier; });
            let selected = filter(weighted, fn(value: Int) -> Bool { ret value > multiplier; });
            ret reduce(selected, 0, fn(acc: Int, value: Int) -> Int { ret acc + value; });
        }
        print(run(4));
        "#,
        "20\n",
    );
}
