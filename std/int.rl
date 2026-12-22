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

    pub static fn minValue() -> Int { ret -9223372036854775807 - 1; }
    pub static fn maxValue() -> Int { ret 9223372036854775807; }

    pub fn checkedAbs(self: Self) -> Int? {
        if self == Int.minValue() { ret Optional.none(); }
        ret Optional.some(if self < 0 { -self } else { self });
    }

    pub fn toFloat(self: Self) -> Float {
        ret new Float { value: Builtin.int64_to_float64(self.value) };
    }

    pub fn toFloatExact(self: Self) -> Float? {
        let converted = self.toFloat();
        let exact = match converted.toInt() { some(value) => value == self, none => false };
        if exact { ret Optional.some(converted); }
        ret Optional.none();
    }

    pub fn bitAnd(self: Self, other: Int) -> Int {
        ret new Int { value: Builtin.int64_and(self.value, other.value) };
    }

    pub fn bitOr(self: Self, other: Int) -> Int {
        ret new Int { value: Builtin.int64_or(self.value, other.value) };
    }

    pub fn bitXor(self: Self, other: Int) -> Int {
        ret new Int { value: Builtin.int64_xor(self.value, other.value) };
    }

    pub fn shiftLeft(self: Self, count: Int) -> Int {
        ret new Int { value: Builtin.int64_shl(self.value, count.value) };
    }

    pub fn shiftRight(self: Self, count: Int) -> Int {
        ret new Int { value: Builtin.int64_shr(self.value, count.value) };
    }

    pub fn bitNot(self: Self) -> Int {
        ret new Int { value: Builtin.int64_not(self.value) };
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
