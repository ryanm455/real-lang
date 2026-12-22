// String indices and lengths refer to UTF-8 bytes.
struct String: ExpressibleByStringLiteral, Equatable, Comparable, Describable, Hashable {
    type Storage = Array<Builtin.UInt8>;
    let bytes: Storage;

    pub fn len(self: Self) -> Int { ret self.bytes.len(); }

    pub fn byte(self: Self, index: Int) -> Int {
        ret new Int { value: Builtin.byte_to_int(self.bytes[index]) };
    }

    pub fn +(self: Self, other: Self) -> String {
        if self.len() == 0 { ret other; }
        if other.len() == 0 { ret self; }
        let mut data = self.bytes;
        let total = self.len() + other.len();
        data.reserve(total);
        Builtin.copy::<Builtin.UInt8>(data.storage, self.len(), other.bytes.storage, 0, other.len());
        data.count = total;
        ret new String { bytes: data };
    }

    // Literal decoding and concatenation preserve valid UTF-8.
    pub fn scalars(self: Self) -> Array<Int> {
        let mut result: Array<Int> = [];
        let mut i = 0;
        while i < self.len() {
            let mut scalar = self.byte(i);
            i = i + 1;
            let mut remaining = 0;
            if scalar >= 240 {
                remaining = 3;
                scalar = scalar % 8;
            } else if scalar >= 224 {
                remaining = 2;
                scalar = scalar % 16;
            } else if scalar >= 192 {
                remaining = 1;
                scalar = scalar % 32;
            }
            while remaining > 0 {
                scalar = scalar * 64 + self.byte(i) % 64;
                i = i + 1;
                remaining = remaining - 1;
            }
            result.append(scalar);
        }
        ret result;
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

    // Division-free 64-bit FNV-1a hash over the same UTF-8 bytes as equality.
    pub fn hash(self: Self) -> Int {
        let mut value = 1469598103934665603;
        let mut index = 0;
        while index < self.len() {
            value = value.bitXor(self.byte(index)) * 1099511628211;
            index = index + 1;
        }
        ret value;
    }

    pub fn describe(self: Self) -> String { ret self; }
}
