// A buffer owns its first count initialized slots. Shared buffers are read-only.
struct Array<T>: Collection, ExpressibleByArrayLiteral, Drop {
    type Element = T;
    type Iter = ArrayIterator<T>;
    let mut storage: Builtin.RawPointer;
    let mut count: Int;
    let mut reserved: Int;

    pub fn len(self: Self) -> Int { ret self.count; }
    pub fn capacity(self: Self) -> Int { ret self.reserved; }

    // Ensure unique writable storage, combining growth and detachment.
    pub fn reserve(mut self: Self, minimum: Int) {
        let unique = Builtin.isUnique::<T>(self.storage);
        if unique {
            if minimum <= self.reserved { ret; }
        }
        let mut capacity = self.reserved;
        if minimum > capacity { capacity = minimum; }
        let data = Builtin.allocate::<T>(capacity);
        if unique {
            // Relocate the live elements without dropping them.
            Builtin.copy::<T>(data, self.storage, self.count);
        } else {
            if Builtin.needsDrop::<T>() {
                let mut i = 0;
                while i < self.count {
                    Builtin.initialize::<T>(data, i, capacity,
                        Builtin.duplicate::<T>(self.storage, i, self.count));
                    i = i + 1;
                }
            } else {
                Builtin.copy::<T>(data, self.storage, self.count);
            }
        }
        if Builtin.release::<T>(self.storage) { Builtin.free::<T>(self.storage); }
        self.storage = data;
        self.reserved = capacity;
    }

    pub fn append(mut self: Self, consuming item: T) {
        let mut next = self.reserved;
        if self.count == next {
            next = self.reserved * 2;
            if next <= self.reserved { next = self.count + 1; }
        }
        self.reserve(next);
        Builtin.initialize::<T>(self.storage, self.count, self.reserved, item);
        self.count = self.count + 1;
    }

    pub fn []=(mut self: Self, index: Int, consuming item: T) {
        self.reserve(0);
        if Builtin.needsDrop::<T>() {
            Builtin.destroy::<T>(self.storage, index, self.count);
        }
        Builtin.initialize::<T>(self.storage, index, self.count, item);
    }

    pub fn [](self: Self, index: Int) -> Element {
        ret Builtin.load::<T>(self.storage, index, self.count);
    }

    pub fn clone(self: Self) -> Self {
        Builtin.retain::<T>(self.storage);
        ret new Array::<T> { storage: self.storage, count: self.count, reserved: self.reserved };
    }

    pub fn push(self: Self, consuming item: T) -> Self {
        let mut result = self.clone();
        result.append(item);
        ret result;
    }

    fn drop(self: Self) {
        if Builtin.release::<T>(self.storage) {
            if Builtin.needsDrop::<T>() {
                let mut remaining = self.count;
                while remaining > 0 {
                    remaining = remaining - 1;
                    Builtin.destroy::<T>(self.storage, remaining, self.count);
                }
            }
            Builtin.free::<T>(self.storage);
        }
    }

    impl Iterable where T: Copyable {
        pub fn makeIterator(self: Self) -> Iter {
            ret new ArrayIterator::<T> { array: self.clone(), index: 0 };
        }
    }

    impl Equatable where T: Equatable {
        pub fn ==(self: Self, other: Self) -> Bool {
            if self.count != other.count { ret false; }
            let mut i = 0;
            while i < self.count {
                if !(self[i] == other[i]) { ret false; }
                i = i + 1;
            }
            ret true;
        }

        pub fn !=(self: Self, other: Self) -> Bool { ret !(self == other); }
    }
}
