fn same<T: Equatable>(left: T, right: T) -> Bool {
    ret left == right;
}

fn sameItems<T: Equatable>(left: Array<T>, right: Array<T>) -> Bool {
    ret same(left, right);
}

fn ascending<C: Collection<Element: Comparable>>(pair: C) -> Bool {
    ret pair[0] < pair[1];
}

fn describe<T: Describable>(value: T) -> String {
    ret value.describe();
}

let names = ["Ada", "Zoë"];
let ordered = ascending(names);
let rows = [names];
let expected = [["Ada", "Zoë"]];
let matches = sameItems(rows, expected);
let count = describe(names.len());
