// std/bool.rl

struct Bool: ExpressibleByBooleanLiteral {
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
}
