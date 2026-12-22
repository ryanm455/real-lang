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
        if !unique && Builtin.needsDrop::<T>() {
            let mut i = 0;
            while i < self.count {
                Builtin.initialize::<T>(data, i, capacity,
                    Builtin.duplicate::<T>(self.storage, i, self.count));
                i = i + 1;
            }
        } else {
            // Relocate live elements without dropping them, or bitwise copy trivial elements.
            Builtin.copy::<T>(data, 0, self.storage, 0, self.count);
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

    pub fn insert(mut self: Self, index: Int, consuming item: T) {
        Builtin.checkRange::<T>(index, index, self.count);
        let mut next = self.reserved;
        if self.count == next {
            next = self.reserved * 2;
            if next <= self.reserved { next = self.count + 1; }
        }
        self.reserve(next);
        if index < self.count {
            Builtin.moveWithin::<T>(self.storage, index, index + 1,
                self.count - index, self.reserved);
        }
        Builtin.initialize::<T>(self.storage, index, self.reserved, item);
        self.count = self.count + 1;
    }

    // Unlike indexed assignment, preserve ownership of the old value.
    // Private to the bundled library; used for dictionary replacement.
    pub fn Builtin_replaceAt(mut self: Self, index: Int, consuming item: T) -> T {
        Builtin.checkRange::<T>(index, index + 1, self.count);
        self.reserve(0);
        let previous = Builtin.take::<T>(self.storage, index, self.count);
        Builtin.initialize::<T>(self.storage, index, self.count, item);
        ret previous;
    }

    pub fn remove(mut self: Self, index: Int) -> T {
        Builtin.checkRange::<T>(index, index + 1, self.count);
        self.reserve(0);
        let removed = Builtin.take::<T>(self.storage, index, self.count);
        let following = self.count - index - 1;
        if following > 0 {
            Builtin.moveWithin::<T>(self.storage, index + 1, index, following, self.reserved);
        }
        self.count = self.count - 1;
        ret removed;
    }

    pub fn pop(mut self: Self) -> T? {
        if self.count == 0 { ret Optional.none(); }
        let index = self.count - 1;
        let removed = self.remove(index);
        ret Optional.some(removed);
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

    // Each callback receives a borrowed item, including non-Copyable elements.
    pub fn map<U>(self: Self, transform: fn(T) -> U) -> Array<U> {
        let mut output: Array<U> = [];
        if self.len() > 0 { output.reserve(self.len()); }
        let mut index = 0;
        while index < self.len() {
            output.append(transform(self[index]));
            index = index + 1;
        }
        ret output;
    }

    pub fn reduce<U>(self: Self, consuming initial: U, combine: fn(U, T) -> U) -> U {
        let mut accumulator = initial;
        let mut index = 0;
        while index < self.len() {
            accumulator = combine(accumulator, self[index]);
            index = index + 1;
        }
        ret accumulator;
    }

    impl Iterable where T: Copyable {
        pub fn filter(self: Self, predicate: fn(T) -> Bool) -> Array<T> {
            let mut output: Array<T> = [];
            let mut index = 0;
            while index < self.len() {
                if predicate(self[index]) {
                    output.append(self[index]);
                }
                index = index + 1;
            }
            ret output;
        }

        pub fn slice(self: Self, start: Int, end: Int) -> Array<T> {
            Builtin.checkRange::<T>(start, end, self.count);
            let length = end - start;
            if length == 0 { ret []; }
            let mut result: Array<T> = [];
            result.reserve(length);
            if !Builtin.needsDrop::<T>() {
                Builtin.copy::<T>(result.storage, 0, self.storage, start, length);
                result.count = length;
            } else {
                let mut index = start;
                while index < end {
                    result.append(self[index]);
                    index = index + 1;
                }
            }
            ret result;
        }

        pub fn makeIterator(self: Self) -> Iter {
            ret new ArrayIterator::<T> { array: self.clone(), index: 0 };
        }
    }

    impl Equatable where T: Equatable {
        pub fn contains(self: Self, item: T) -> Bool {
            ret match self.firstIndex(item) { some(index) => true, none => false };
        }

        pub fn firstIndex(self: Self, item: T) -> Int? {
            let mut index = 0;
            while index < self.count {
                if self[index] == item { ret Optional.some(index); }
                index = index + 1;
            }
            ret Optional.none();
        }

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
