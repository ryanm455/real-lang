mod common;
use common::*;

#[test]
#[cfg(target_os = "linux")]
fn collisions_resize_replacements_and_missing_keys() {
    assert_stdout(
        r#"
struct Colliding: Equatable, Hashable {
    let id: Int;
    pub fn hash(self: Self) -> Int { ret -1; }
    pub fn ==(self: Self, other: Self) -> Bool { ret self.id == other.id; }
    pub fn !=(self: Self, other: Self) -> Bool { ret !(self == other); }
}
fn key(id: Int) -> Colliding { ret new Colliding { id: id }; }
fn sentinel(value: Int?) -> Int {
    ret match value { some(actual) => actual, none => -1 };
}
let mut items = dictionary::<Colliding, Int>();
for i in range(0, 20) { items.insert(key(i), i * 2); }
print(items.len());
print(sentinel(items.insert(key(7), 71)));
print(sentinel(items.get(key(7))));
print(sentinel(items.remove(key(6))));
print(sentinel(items.remove(key(6))));
print(sentinel(items.get(key(39))));
print(items.len());
let mut total = 0;
for i in range(0, 20) {
    if items.containsKey(key(i)) { total = total + sentinel(items.get(key(i))); }
}
print(total);
"#,
        "20\n14\n71\n12\n-1\n-1\n19\n425\n",
    );
}

#[test]
#[cfg(target_os = "linux")]
fn copied_dictionary_and_iteration_snapshot_are_independent() {
    assert_stdout(
        r#"
fn display(value: Array<String>?) -> String {
    ret match consuming value { some(items) => items[0], none => "missing" };
}
let mut items = dictionary::<String, Array<String>>();
items.insert("Zoë", ["first"]);
items.insert("Ada", ["second"]);
let original = items;
items.insert("Zoë", ["changed"]);
for entry in items {
    print("\(entry.key):\(entry.value[0])");
    items.remove(entry.key);
}
print(items.len());
print(original.len());
print(display(original.get("Zoë")));
print(display(original.get("Zoe")));
let mut truth = dictionary::<Bool, Int>();
truth.insert(true, 1);
truth.insert(false, 0);
print(truth.len());
"#,
        "Zoë:changed\nAda:second\n0\n2\nfirst\nmissing\n2\n",
    );
}

#[test]
#[cfg(target_os = "linux")]
fn dictionary_transfers_unique_values_and_drops_each_exactly_once() {
    assert_stdout(
        r#"
struct Resource: Drop {
    let id: Int;
    fn drop(self: Self) { print("drop \(self.id)"); }
}
fn look(consuming option: Resource?) {
    match consuming option {
        some(value) => print("took \(value.id)"),
        none => print("missing")
    };
}
fn exercise() {
    let mut items = dictionary::<String, Resource>();
    items.insert("one", new Resource { id: 1 });
    items.insert("two", new Resource { id: 2 });
    look(items.insert("one", new Resource { id: 3 }));
    look(items.remove("two"));
    look(items.remove("two"));
    for name in items.keys() { print(name); }
    print(items.containsKey("one"));
}
exercise();
"#,
        "took 1\ndrop 1\ntook 2\ndrop 2\nmissing\none\ntrue\ndrop 3\n",
    );
}

#[test]
#[cfg(target_os = "linux")]
fn sets_deduplicate_preserve_order_and_copy_independence() {
    assert_stdout(
        r#"
let mut names = set::<String>();
print(names.insert("Zoë"));
print(names.insert("Ada"));
print(names.insert("Zoë"));
let alias = names;
print(names.remove("Zoë"));
print(names.remove("Zoë"));
print(names.contains("Ada"));
print(names.contains("Zoë"));
print(names.len());
for item in alias { print(item); }
"#,
        "true\ntrue\nfalse\ntrue\nfalse\ntrue\nfalse\n1\nZoë\nAda\n",
    );
}

#[test]
fn collection_bounds_reject_unhashable_and_move_only_get() {
    assert_error(
        "struct Key {} let d = dictionary::<Key, Int>();",
        "Equatable",
    );
    assert_error(
        "struct R: Drop { fn drop(self: Self) {} } let d = dictionary::<Int,R>(); let v = d.get(1);",
        "Field not found in struct Dictionary",
    );
}

#[test]
#[cfg(target_os = "linux")]
fn integer_sets_resize_and_accept_the_minimum_signed_key() {
    assert_stdout(
        r#"
let mut values = set::<Int>();
for number in range(-20, 21) { values.insert(number); }
let minimum = 0 - 9223372036854775807 - 1;
print(values.insert(minimum));
print(values.insert(minimum));
print(values.contains(minimum));
print(values.contains(-20));
print(values.contains(20));
print(values.contains(21));
print(values.remove(minimum));
print(values.contains(minimum));
print(values.len());
"#,
        "true\nfalse\ntrue\ntrue\ntrue\nfalse\ntrue\nfalse\n41\n",
    );
}
