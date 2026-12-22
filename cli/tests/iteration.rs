mod common;
use common::*;

#[test]
#[cfg(target_os = "linux")]
fn arrays_ranges_nesting_and_snapshot_mutation() {
    assert_stdout(
        r#"
let empty: Array<Int> = [];
for value in empty { print(value); }
for value in [42] { print(value); }
for value in range(4, 2) { print(value); }
for a in range(0, 2) {
    for b in range(0, 2) {
        print(a * 10 + b);
    }
}
let mut words = ["one", "two"];
for word in words {
    print(word);
    words.append("later");
}
print(words.len());
"#,
        "42\n0\n1\n10\n11\none\ntwo\n4\n",
    );
}

#[test]
#[cfg(target_os = "linux")]
fn custom_iterator_source_is_evaluated_once() {
    assert_stdout(
        r#"
struct Countdown: Iterable {
    type Element = Int;
    type Iter = Window;
    let count: Int;
    pub fn makeIterator(self: Self) -> Iter {
        ret new Window { current: self.count };
    }
}
struct Window: Iterator {
    type Element = Int;
    let mut current: Int;
    pub fn hasNext(self: Self) -> Bool { ret self.current > 0; }
    pub fn next(mut self: Self) -> Element {
        let value = self.current;
        self.current = self.current - 1;
        ret value;
    }
}
fn open() -> Countdown {
    print("open");
    ret new Countdown { count: 3 };
}
fn count<C: Iterable<Iter: Iterator>>(source: C) -> Int {
    let mut result = 0;
    for value in source { result = result + 1; }
    ret result;
}
for value in open() { print(value); }
print(count(open()));
"#,
        "open\n3\n2\n1\nopen\n3\n",
    );
}

#[test]
fn rejects_non_iterable_sources_and_out_of_scope_bindings() {
    assert_error("for value in 42 { print(value); }", "Iterable");
    assert_error(
        "for value in [1] { print(value); } print(value);",
        "Undeclared variable",
    );
}

#[test]
#[cfg(target_os = "linux")]
fn return_break_and_continue_drop_move_only_elements_and_nested_locals() {
    assert_stdout(
        r#"
struct Resource: Drop {
    let id: Int;
    fn drop(self: Self) { print("drop \(self.id)"); }
}
struct Source: Iterable {
    type Element = Resource;
    type Iter = ResourceIterator;
    pub fn makeIterator(self: Self) -> Iter {
        ret new ResourceIterator { nextId: 1 };
    }
}
struct ResourceIterator: Iterator {
    type Element = Resource;
    let mut nextId: Int;
    pub fn hasNext(self: Self) -> Bool { ret self.nextId <= 3; }
    pub fn next(mut self: Self) -> Element {
        let value = new Resource { id: self.nextId };
        self.nextId = self.nextId + 1;
        ret value;
    }
}
fn first() -> Int {
    for item in new Source {} {
        print(item.id);
        ret 9;
    }
    ret 0;
}
print(first());
for item in new Source {} {
    if item.id == 1 {
        let nested = new Resource { id: 10 };
        print(nested.id);
        continue;
    }
    if item.id == 2 {
        let nested = new Resource { id: 20 };
        print(nested.id);
        break;
    }
    print(item.id);
}
print("done");
"#,
        "1\ndrop 1\n9\n10\ndrop 10\ndrop 1\n20\ndrop 20\ndrop 2\ndone\n",
    );
}
