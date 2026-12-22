struct Float: ExpressibleByFloatLiteral, Equatable, Comparable {
    let value: Builtin.Float64;

    pub fn init(value: Float) -> Float { ret value; }

    pub fn +(self: Self, other: Self) -> Float {
        ret new Float { value: Builtin.float64_add(self.value, other.value) };
    }

    pub fn -(self: Self, other: Self) -> Float {
        ret new Float { value: Builtin.float64_sub(self.value, other.value) };
    }

    pub fn *(self: Self, other: Self) -> Float {
        ret new Float { value: Builtin.float64_mul(self.value, other.value) };
    }

    pub fn /(self: Self, other: Self) -> Float {
        ret new Float { value: Builtin.float64_div(self.value, other.value) };
    }

    pub fn ==(self: Self, other: Self) -> Bool {
        ret new Bool { value: Builtin.float64_eq(self.value, other.value) };
    }

    pub fn !=(self: Self, other: Self) -> Bool {
        ret new Bool { value: Builtin.float64_ne(self.value, other.value) };
    }

    pub fn <(self: Self, other: Self) -> Bool {
        ret new Bool { value: Builtin.float64_lt(self.value, other.value) };
    }

    pub fn <=(self: Self, other: Self) -> Bool {
        ret new Bool { value: Builtin.float64_le(self.value, other.value) };
    }

    pub fn >(self: Self, other: Self) -> Bool {
        ret new Bool { value: Builtin.float64_gt(self.value, other.value) };
    }

    pub fn >=(self: Self, other: Self) -> Bool {
        ret new Bool { value: Builtin.float64_ge(self.value, other.value) };
    }

    pub fn abs(self: Self) -> Float {
        ret new Float { value: Builtin.float64_abs(self.value) };
    }

    pub fn sqrt(self: Self) -> Float {
        ret new Float { value: Builtin.float64_sqrt(self.value) };
    }

    pub fn floor(self: Self) -> Float {
        ret new Float { value: Builtin.float64_floor(self.value) };
    }

    pub fn ceil(self: Self) -> Float {
        ret new Float { value: Builtin.float64_ceil(self.value) };
    }

    pub fn round(self: Self) -> Float {
        ret new Float { value: Builtin.float64_nearest(self.value) };
    }

    pub fn trunc(self: Self) -> Float {
        ret new Float { value: Builtin.float64_trunc(self.value) };
    }

    pub static fn nan() -> Float { ret 0.0 / 0.0; }
    pub static fn infinity() -> Float { ret 1.0 / 0.0; }

    pub fn isNaN(self: Self) -> Bool { ret self != self; }
    pub fn isInfinite(self: Self) -> Bool { ret self.abs() == Float.infinity(); }
    pub fn isFinite(self: Self) -> Bool { ret !self.isNaN() && !self.isInfinite(); }

    pub fn toInt(self: Self) -> Int? {
        // NaN fails the ordered check. The lower bound is inclusive, and the
        // upper bound is the first positive Float outside the Int domain.
        if self >= -9223372036854775808.0 && self < 9223372036854775808.0 {
            ret Optional.some(new Int { value: Builtin.float64_to_int64(self.value) });
        }
        ret Optional.none();
    }
}
