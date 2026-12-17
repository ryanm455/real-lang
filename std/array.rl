// Only the first count slots are initialized. The buffer is uniquely owned.
struct Array<T>: Collection, ExpressibleByArrayLiteral, Drop {
    type Element = T;
    let mut storage: Builtin.RawPointer;
    let mut count: Int;
    let mut reserved: Int;

    pub fn capacity(self: Self) -> Int { ret self.reserved; }

    pub fn reserve(mut self: Self, minimum: Int) {
        if minimum > self.reserved {
            let data = Builtin.allocate::<T>(minimum);
            // Relocate initialized elements without destroying the old copies.
            Builtin.copy::<T>(data, self.storage, self.count);
            Builtin.free::<T>(self.storage);
            self.storage = data;
            self.reserved = minimum;
        }
    }

    pub fn append(mut self: Self, consuming item: T) {
        if self.count == self.reserved {
            let mut next = self.reserved * 2;
            if next <= self.reserved { next = self.count + 1; }
            self.reserve(next);
        }
        Builtin.initialize::<T>(self.storage, self.count, self.reserved, item);
        self.count = self.count + 1;
    }

    pub fn []=(mut self: Self, index: Int, consuming item: T) {
        if Builtin.needsDrop::<T>() {
            Builtin.destroy::<T>(self.storage, index, self.count);
        }
        Builtin.initialize::<T>(self.storage, index, self.count, item);
    }

    pub fn len(self: Self) -> Int { ret self.count; }

    pub fn [](self: Self, index: Int) -> Element {
        ret Builtin.load::<T>(self.storage, index, self.count);
    }

    pub fn clone(self: Self) -> Self {
        let data = Builtin.allocate::<T>(self.count);
        Builtin.copy::<T>(data, self.storage, self.count);
        ret new Array::<T> { storage: data, count: self.count, reserved: self.count };
    }

    pub fn push(self: Self, item: T) -> Self {
        let n = self.count + 1;
        let data = Builtin.allocate::<T>(n);
        Builtin.copy::<T>(data, self.storage, self.count);
        Builtin.store::<T>(data, self.count, n, item);
        ret new Array::<T> { storage: data, count: n, reserved: n };
    }

    fn drop(self: Self) {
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
