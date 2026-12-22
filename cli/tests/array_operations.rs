mod common;
use common::*;

#[test]
#[cfg(target_os = "linux")]
fn array_search_and_mutations_preserve_order_and_aliases() {
    assert_stdout(
        r#"
let mut values = ["a", "b", "a"];
values.reserve(8);
let alias = values;
print(values.contains("b"));
print(values.contains("z"));
print(match values.firstIndex("a") { some(index) => index, none => -1 });
print(match values.firstIndex("z") { some(index) => index, none => -1 });
values.insert(0, "head");
values.insert(2, "middle");
values.insert(values.len(), "tail");
print(values.remove(3));
print(match values.pop() { some(value) => value, none => "empty" });
for value in values { print(value); }
for value in alias { print(value); }
print(values.capacity());
let mut empty: Array<Int> = [];
print(match empty.firstIndex(0) { some(index) => index, none => -1 });
print(match empty.pop() { some(value) => value, none => -1 });
"#,
        "true\nfalse\n0\n-1\nb\ntail\nhead\na\nmiddle\na\na\nb\na\n8\n-1\n-1\n",
    );
}

#[test]
#[cfg(target_os = "linux")]
fn copyable_slice_outlives_source_and_has_independent_mutation() {
    assert_stdout(
        r#"
fn makeSlice() -> Array<Array<String>> {
    let mut source = [["outside"], ["one"], ["two"], ["outside"]];
    let selected = source.slice(1, 3);
    source[1] = ["changed source"];
    ret selected;
}
let mut result = makeSlice();
let other = result;
result[0] = ["changed slice"];
print(other[0][0]);
print(other[1][0]);
print(result[0][0]);
print(result.slice(2, 2).len());
"#,
        "one\ntwo\nchanged slice\n0\n",
    );
}

#[test]
#[cfg(target_os = "linux")]
fn mutating_array_operations_transfer_unique_resources_without_copying() {
    assert_stdout(
        r#"
struct Resource: Drop, Equatable {
    let id: Int;
    fn drop(self: Self) { print("drop \(self.id)"); }
    pub fn ==(self: Self, other: Self) -> Bool { ret self.id == other.id; }
    pub fn !=(self: Self, other: Self) -> Bool { ret !(self == other); }
}
fn exercise() {
    let mut xs = [new Resource { id: 1 }, new Resource { id: 3 }];
    let needle = new Resource { id: 3 };
    print(xs.contains(needle));
    print(match xs.firstIndex(needle) { some(index) => index, none => -1 });
    xs.reserve(8);
    xs.insert(1, new Resource { id: 2 });
    let removed = xs.remove(1);
    print("removed \(removed.id)");
    let popped = xs.pop();
    match consuming popped {
        some(value) => print("popped \(value.id)"),
        none => print("empty")
    };
    print("still \(xs[0].id)");
}
exercise();
"#,
        "true\n1\nremoved 2\npopped 3\ndrop 3\nstill 1\ndrop 2\ndrop 3\ndrop 1\n",
    );
}

#[test]
fn search_requires_equality_and_slice_requires_copyability() {
    assert_error(
        "struct R { let id: Int; } let xs = [new R {id:1}]; let n = xs.contains(new R {id:1});",
        "Field not found in struct Array",
    );
    assert_error(
        "struct R: Drop { fn drop(self: Self) {} } let xs = [new R {}]; let s = xs.slice(0, 1);",
        "Field not found in struct Array",
    );
}

#[test]
#[cfg(target_os = "linux")]
fn removing_and_popping_from_shared_storage_preserves_all_references() {
    assert_stdout(
        r#"
let mut modified = [["one"], ["two"], ["three"]];
let original = modified;
let removed = modified.remove(1);
let afterRemoval = modified;
let popped = modified.pop();
print(removed[0]);
print(match popped { some(value) => value[0], none => "empty" });
print(modified[0][0]);
for item in original { print(item[0]); }
for item in afterRemoval { print(item[0]); }
"#,
        "two\nthree\none\none\ntwo\nthree\none\nthree\n",
    );
}
