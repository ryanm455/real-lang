extern fn check(n: Int, ok: Bool);
fn orderedPair<T: Comparable + Equatable>(a: T, b: T) {
    check(43, a < b);
    check(43, b > a);
    check(43, a <= b);
    check(43, b >= a);
    check(43, a != b);
    check(43, !(a == b));
    check(43, a == a);
    check(43, !(a != a));
    check(43, a <= a);
    check(43, a >= a);
    check(43, !(a < a));
    check(43, !(a > a));
    check(43, !(b <= a));
    check(43, !(a >= b));
}
fn checkText<T: Describable>(x: T, expectedText: String) {
    let text = describe(x);
    check(43, same(text, expectedText));
}
check(43, ordered);
check(43, matches);
let empty: Array<Int> = [];
let one = [1];
let two = [1, 2];
let different = [1, 3];
check(43, sameItems(empty, empty));
check(43, empty != one);
check(43, !(two == one));
check(43, !sameItems(one, two));
check(43, !sameItems(two, different));
let other = [["Ada", "Zoe"]];
check(43, rows != other);
let min = (0 - 9223372036854775807) - 1;
orderedPair(min, 1);
orderedPair(false, true);
let blank = "";
let prefix = "a";
let word = "abc";
let unicode = "é";
orderedPair(blank, prefix);
orderedPair(prefix, word);
orderedPair(word, unicode);
let minimum = "-9223372036854775808";
let maximum = "9223372036854775807";
let zero = "0";
let yes = "true";
let no = "false";
checkText(min, minimum);
checkText(9223372036854775807, maximum);
checkText(0, zero);
checkText(true, yes);
checkText(false, no);
checkText(unicode, unicode);

struct Resource: Drop, Equatable {
    let id: Int;
    pub fn drop(self: Self) {}
    pub fn ==(self: Self, other: Self) -> Bool { ret self.id == other.id; }
    pub fn !=(self: Self, other: Self) -> Bool { ret !(self == other); }
}

let resources = [new Resource { id: 43 }];
let others = [new Resource { id: 43 }];
check(43, sameItems(resources, others));
check(resources[0].id, resources == others);
