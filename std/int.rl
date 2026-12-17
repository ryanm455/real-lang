struct Int: ExpressibleByIntegerLiteral {
    let value: Builtin.Int64;

    pub fn init(value: Builtin.Int64) -> Int {
        ret new Int { value: value };
    }

    pub fn +(self: Int, other: Int) -> Int {
        ret new Int { value: Builtin.int64_add(self.value, other.value) };
    }

    pub fn -(self: Int, other: Int) -> Int {
        ret new Int { value: Builtin.int64_sub(self.value, other.value) };
    }

    pub fn *(self: Int, other: Int) -> Int {
        ret new Int { value: Builtin.int64_mul(self.value, other.value) };
    }

    pub fn /(self: Int, other: Int) -> Int {
        ret new Int { value: Builtin.int64_div(self.value, other.value) };
    }

    pub fn %(self: Int, other: Int) -> Int {
        ret new Int { value: Builtin.int64_rem(self.value, other.value) };
    }

    pub fn ==(self: Int, other: Int) -> Bool {
        ret new Bool { value: Builtin.int64_eq(self.value, other.value) };
    }

    pub fn !=(self: Int, other: Int) -> Bool {
        ret new Bool { value: Builtin.int64_ne(self.value, other.value) };
    }

    pub fn <(self: Int, other: Int) -> Bool {
        ret new Bool { value: Builtin.int64_lt(self.value, other.value) };
    }

    pub fn >(self: Int, other: Int) -> Bool {
        ret new Bool { value: Builtin.int64_gt(self.value, other.value) };
    }

    pub fn <=(self: Int, other: Int) -> Bool {
        ret new Bool { value: Builtin.int64_le(self.value, other.value) };
    }

    pub fn >=(self: Int, other: Int) -> Bool {
        ret new Bool { value: Builtin.int64_ge(self.value, other.value) };
    }
}
