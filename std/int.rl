struct Int: ExpressibleByIntegerLiteral, Equatable, Comparable, Describable, Hashable {
    let value: Builtin.Int64;

    pub fn init(value: Int) -> Int {
        ret value;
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

    pub fn hash(self: Self) -> Int { ret self; }

    pub fn describe(self: Self) -> String {
        if self == 0 { ret "0"; }
        // Keep the dividend signed so the smallest Int never needs negating.
        let mut data: Array<Builtin.UInt8> = [];
        data.reserve(20);
        let mut n = self;
        while n != 0 {
            let mut digit = n % 10;
            if digit < 0 { digit = 0 - digit; }
            data.append(Builtin.int_to_byte((48 + digit).value));
            n = n / 10;
        }
        if self < 0 { data.append(Builtin.int_to_byte(45)); }
        let mut left = 0;
        let mut right = data.len() - 1;
        while left < right {
            let saved = data[left];
            data[left] = data[right];
            data[right] = saved;
            left = left + 1;
            right = right - 1;
        }
        ret new String { bytes: data };
    }
}
