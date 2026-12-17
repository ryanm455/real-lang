// String indices and lengths refer to UTF-8 bytes.
struct String: ExpressibleByStringLiteral, Equatable, Comparable, Describable {
    type Storage = Array<Builtin.UInt8>;
    let bytes: Storage;

    pub fn len(self: Self) -> Int { ret self.bytes.len(); }

    pub fn byte(self: Self, index: Int) -> Int {
        ret new Int { value: Builtin.byte_to_int(self.bytes[index]) };
    }

    pub fn clone(self: Self) -> Self {
        ret new String { bytes: self.bytes.clone() };
    }

    // Compare unsigned UTF-8 bytes. A proper prefix sorts first.
    pub fn compare(self: Self, other: Self) -> Int {
        let mut i = 0;
        while i < self.len() {
            if i == other.len() { ret 1; }
            let delta = self.byte(i) - other.byte(i);
            if delta != 0 { ret delta; }
            i = i + 1;
        }
        ret self.len() - other.len();
    }

    pub fn ==(self: Self, other: Self) -> Bool { ret self.compare(other) == 0; }
    pub fn !=(self: Self, other: Self) -> Bool { ret self.compare(other) != 0; }
    pub fn <(self: Self, other: Self) -> Bool { ret self.compare(other) < 0; }
    pub fn <=(self: Self, other: Self) -> Bool { ret self.compare(other) <= 0; }
    pub fn >(self: Self, other: Self) -> Bool { ret self.compare(other) > 0; }
    pub fn >=(self: Self, other: Self) -> Bool { ret self.compare(other) >= 0; }

    pub fn describe(self: Self) -> String { ret self; }
}
