// std/bool.rl

struct Bool: ExpressibleByBooleanLiteral, Equatable, Comparable, Describable, Hashable {
    let value: Builtin.Bool;

    pub fn init(value: Bool) -> Bool {
        ret value;
    }

    pub fn ==(self: Bool, other: Bool) -> Bool {
        ret new Bool { value: Builtin.bool_eq(self.value, other.value) };
    }

    pub fn !=(self: Bool, other: Bool) -> Bool {
        ret new Bool { value: Builtin.bool_neq(self.value, other.value) };
    }

    pub fn <(self: Self, other: Self) -> Bool {
        if self { ret false; }
        ret other;
    }

    pub fn >(self: Self, other: Self) -> Bool { ret other < self; }
    pub fn <=(self: Self, other: Self) -> Bool { ret !(other < self); }
    pub fn >=(self: Self, other: Self) -> Bool { ret !(self < other); }

    pub fn xor(self: Self, other: Self) -> Bool { ret self != other; }

    pub fn hash(self: Self) -> Int {
        if self { ret 1; }
        ret 0;
    }

    pub fn describe(self: Self) -> String {
        if self { ret "true"; }
        ret "false";
    }
}
