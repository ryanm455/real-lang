// A buffer owns exactly count initialized elements. A push builds a new buffer.
struct Array<T>: Collection, ExpressibleByArrayLiteral, Drop {
    type Element = T;
    let storage: Builtin.RawPointer;
    let count: Int;

    pub fn len(self: Self) -> Int { ret self.count; }

    pub fn [](self: Self, index: Int) -> Element {
        ret Builtin.load::<T>(self.storage, index, self.count);
    }

    pub fn clone(self: Self) -> Self {
        let data = Builtin.allocate::<T>(self.count);
        Builtin.copy::<T>(data, self.storage, self.count);
        ret new Array::<T> { storage: data, count: self.count };
    }

    pub fn push(self: Self, item: T) -> Self {
        let n = self.count + 1;
        let data = Builtin.allocate::<T>(n);
        Builtin.copy::<T>(data, self.storage, self.count);
        Builtin.store::<T>(data, self.count, n, item);
        ret new Array::<T> { storage: data, count: n };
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
