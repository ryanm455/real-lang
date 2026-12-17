// String indices and lengths refer to UTF-8 bytes.
struct String: ExpressibleByStringLiteral {
    type Storage = Array<Builtin.UInt8>;
    let bytes: Storage;

    pub fn len(self: Self) -> Int { ret self.bytes.len(); }

    pub fn byte(self: Self, index: Int) -> Int {
        ret new Int { value: Builtin.byte_to_int(self.bytes[index]) };
    }

    pub fn clone(self: Self) -> Self {
        ret new String { bytes: self.bytes.clone() };
    }
}
