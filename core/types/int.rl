
protocol ExpressibleByIntegerLiteral {
    fn init(value: IntLiteralType): Self;
}

protocol ExpressibleByBooleanLiteral {
    fn init(value: BooleanLiteralType): Self;
}

struct Bool: ExpressibleByBooleanLiteral {
    let rawValue: Int1;

    fn init(value: BooleanLiteralType): Bool {
        ret Bool { rawValue: Int1.init(value) };
    }

    fn ==(self: Bool, other: Bool): Bool {
        ret self.rawValue == other.rawValue;
    }

    fn !=(self: Bool, other: Bool): Bool {
        ret self.rawValue != other.rawValue;
    }

    fn <(self: Bool, other: Bool): Bool {
        ret self.rawValue < other.rawValue;
    }

    fn <=(self: Bool, other: Bool): Bool {
        ret self.rawValue <= other.rawValue;
    }

    fn >(self: Bool, other: Bool): Bool {
        ret self.rawValue > other.rawValue;
    }

    fn >=(self: Bool, other: Bool): Bool {
        ret self.rawValue >= other.rawValue;
    }
}

struct Int1: ExpressibleByIntegerLiteral {
    let rawValue: RawInt1;

    fn init(value: IntLiteralType): Int1 {
        ret Int1 { rawValue: value };
    }

    fn +(self: Int1, other: Int1): Int1 {
        ret Int1.init(Builtin.icmp_add(self.rawValue, other.rawValue));
    }

    fn -(self: Int1, other: Int1): Int1 {
        ret Int1.init(Builtin.icmp_sub(self.rawValue, other.rawValue));
    }

    fn *(self: Int1, other: Int1): Int1 {
        ret Int1.init(Builtin.icmp_mul(self.rawValue, other.rawValue));
    }

    fn /(self: Int1, other: Int1): Int1 {
        ret Int1.init(Builtin.icmp_div(self.rawValue, other.rawValue));
    }

    fn %(self: Int1, other: Int1): Int1 {
        ret Int1.init(Builtin.icmp_mod(self.rawValue, other.rawValue));
    }

    fn ==(self: Int1, other: Int1): Bool {
        ret Bool.init(Builtin.icmp_eq(self.rawValue, other.rawValue));
    }

    fn !=(self: Int1, other: Int1): Bool {
        ret Bool.init(Builtin.icmp_ne(self.rawValue, other.rawValue));
    }

    fn <(self: Int1, other: Int1): Bool {
        ret Bool.init(Builtin.icmp_lt(self.rawValue, other.rawValue));
    }

    fn <=(self: Int1, other: Int1): Bool {
        ret Bool.init(Builtin.icmp_le(self.rawValue, other.rawValue));
    }

    fn >(self: Int1, other: Int1): Bool {
        ret Bool.init(Builtin.icmp_gt(self.rawValue, other.rawValue));
    }

    fn >=(self: Int1, other: Int1): Bool {
        ret Bool.init(Builtin.icmp_ge(self.rawValue, other.rawValue));
    }
}

struct Int8: ExpressibleByIntegerLiteral {
    let rawValue: RawInt8;

    fn init(value: IntLiteralType): Int8 {
        ret Int8 { rawValue: value };
    }

    fn +(self: Int8, other: Int8): Int8 {
        ret Int8.init(Builtin.icmp_add(self.rawValue, other.rawValue));
    }

    fn -(self: Int8, other: Int8): Int8 {
        ret Int8.init(Builtin.icmp_sub(self.rawValue, other.rawValue));
    }

    fn *(self: Int8, other: Int8): Int8 {
        ret Int8.init(Builtin.icmp_mul(self.rawValue, other.rawValue));
    }

    fn /(self: Int8, other: Int8): Int8 {
        ret Int8.init(Builtin.icmp_div(self.rawValue, other.rawValue));
    }

    fn %(self: Int8, other: Int8): Int8 {
        ret Int8.init(Builtin.icmp_mod(self.rawValue, other.rawValue));
    }

    fn ==(self: Int8, other: Int8): Bool {
        ret Bool.init(Builtin.icmp_eq(self.rawValue, other.rawValue));
    }

    fn !=(self: Int8, other: Int8): Bool {
        ret Bool.init(Builtin.icmp_ne(self.rawValue, other.rawValue));
    }

    fn <(self: Int8, other: Int8): Bool {
        ret Bool.init(Builtin.icmp_lt(self.rawValue, other.rawValue));
    }

    fn <=(self: Int8, other: Int8): Bool {
        ret Bool.init(Builtin.icmp_le(self.rawValue, other.rawValue));
    }

    fn >(self: Int8, other: Int8): Bool {
        ret Bool.init(Builtin.icmp_gt(self.rawValue, other.rawValue));
    }

    fn >=(self: Int8, other: Int8): Bool {
        ret Bool.init(Builtin.icmp_ge(self.rawValue, other.rawValue));
    }
}

# TODO: Change this to Int32
type Int = Int8;


fn main(): Int8 {
    let a: Int = 1;
    let b: Int = 2;
    let c: Int = a + b;
    let d: Int = a - b;
    let e: Int = a * b;
    let f: Int = a / b;
    let g: Int = a % b;
    let h: Bool = a == b;
    let i: Bool = a != b;
    let j: Bool = a < b;
    let k: Bool = a <= b;
    let l: Bool = a > b;
    let m: Bool = a >= b;

    ret a;
}