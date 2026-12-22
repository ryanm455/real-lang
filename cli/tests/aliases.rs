mod common;

#[cfg(target_os = "linux")]
#[test]
fn aliases_forward_through_generic_signatures_and_specialize_once() {
    common::assert_stdout(
        r#"
        type Number = Later;
        type Container<X> = Box<X>;
        type Later = Int;
        struct Box<T> { let value: T; }

        fn take<T: Copyable>(box: Container<T>) -> T {
            ret box.value;
        }

        let a: Container<Number> = new Box::<Int> { value: 4 };
        let b: Box<Int> = a;
        print("\(take(a))");
        print("\(take::<Int>(b))");
        print("\(take::<Number>(b))");
        "#,
        "4\n4\n4\n",
    );
}

#[cfg(target_os = "linux")]
#[test]
fn nested_generic_aliases_honor_shadowing_and_owner_parameters() {
    common::assert_stdout(
        r#"
        type Num = Int;
        type Root = Num;
        struct Parent<T> {
            type Local = Other;
            type Other = T;
            type Pair<T> = (Local, T);
            let value: Local;

            pub fn pick<U: Copyable>(self: Self, value: Pair<U>) -> U {
                ret value.1;
            }
        }

        let a = new Parent::<Int> { value: 1 };
        let pair: Parent<Int>.Pair<Bool> = (3, true);
        let outer: Root = pair.0;
        if a.pick::<Bool>(pair) {}
        fn shadow() {
            type Num = Bool;
            let x: Root = 7;
            let y: Num = true;
            if y { print("\(x)"); }
        }
        shadow();
        print("\(outer)");
        "#,
        "7\n3\n",
    );
}

#[test]
fn alias_cycles_and_invalid_arity_point_to_the_source() {
    use std::{fs, process::Command};
    common::assert_error(
        "type First = Second;\ntype Second = First;\nlet x: First = 1;",
        "Cyclic type definition",
    );
    common::assert_error(
        "type A<T> = B<T>;\ntype B<T> = A<T>;\nlet x: A<Int> = 1;",
        "Cyclic type definition",
    );
    common::assert_error(
        "struct C<T> { type Loop<U> = C<Array<T>>.Loop<U>; let x: T; }\nlet y: C<Int>.Loop<Bool> = 0;",
        "Cyclic type definition",
    );
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.rl"),
        "type Id<T> = T;\nlet x: Id<Int, Bool> = 1;",
    )
    .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_cli"))
        .current_dir(dir.path())
        .args(["--analyze-only", "main.rl"])
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(1), "{errors}");
    assert!(
        errors.contains("Type alias Id expects 1 type arguments, found 2"),
        "{errors}"
    );
    assert!(errors.contains("main.rl:2:8"), "{errors}");
    common::assert_error(
        "struct A { type Id<T> = T; }\nlet x: A.Id = 1;",
        "Type alias A.Id expects 1 type arguments, found 0",
    );
    common::assert_error(
        "type Bad<T, T> = T;",
        "Invalid or duplicate alias parameter T",
    );
}
