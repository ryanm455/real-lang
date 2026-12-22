#![cfg(unix)]

mod common;

use common::{build_and_run_in, project};

fn assert_modes_agree(source: &str, expected: &str) {
    let (dir, _) = project(&[("main.rl", source)]);
    for level in ["none", "speed", "speed_and_size"] {
        let mut args = vec!["main.rl", "-o", "program", "-O", level];
        let optimized = build_and_run_in(dir.path(), &args, &dir.path().join("program"));
        args.push("--no-mir-opt");
        let reference = build_and_run_in(dir.path(), &args, &dir.path().join("program"));
        assert_eq!(reference.stdout, expected.as_bytes(), "reference: {level}");
        assert_eq!(optimized.stdout, reference.stdout, "optimized: {level}");
    }
}

#[test]
fn array_copies_counted_loops_and_captured_callbacks_agree_across_mir_modes() {
    assert_modes_agree(
        r#"
        fn run(offset: Int) {
            let mut items = [3, 5, 8];
            let original = items;
            items[1] = 2;
            let mut total = 0;
            let mut i = 0;
            while i < items.len() {
                total = total + items[i];
                i = i + 1;
            }
            print(total);
            print(original[1]);
            let weighted = original.map(fn(n) { ret n + offset; });
            print(weighted.reduce(0, fn(acc, n) { ret acc + n; }));
        }
        run(2);
        "#,
        "13\n5\n22\n",
    );
}

#[test]
fn ownership_and_control_flow_agree_across_mir_modes() {
    assert_modes_agree(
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
fn emitted_reference_mir_preserves_a_dead_branch() {
    let (dir, _) = project(&[(
        "main.rl",
        r#"if true { print("chosen"); } else { print("unused"); }"#,
    )]);
    let mut args = vec!["main.rl", "-o", "program", "--emit-mir"];
    for reference in [false, true] {
        if reference {
            args.push("--no-mir-opt");
        }
        let output = build_and_run_in(dir.path(), &args, &dir.path().join("program"));
        assert_eq!(output.stdout, b"chosen\n");
        let mir = std::fs::read_to_string(dir.path().join("program.mir")).unwrap();
        let (_, main) = mir.split_once("fn main(").expect("main in emitted MIR");
        let (body, _) = main.split_once("\n}").expect("end of main in emitted MIR");
        assert_eq!(body.contains("\"unused\""), reference, "{body}");
    }
}
