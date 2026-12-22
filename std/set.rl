struct Set<T: Equatable + Hashable + Copyable>: Iterable {
    type Element = T;
    type Iter = ArrayIterator<T>;

    let mut Builtin_dictionary: Dictionary<T, Bool>;

    pub fn len(self: Self) -> Int { ret self.Builtin_dictionary.len(); }

    pub fn contains(self: Self, item: T) -> Bool {
        ret self.Builtin_dictionary.containsKey(item);
    }

    // Return true only when the set gains an element.
    pub fn insert(mut self: Self, item: T) -> Bool {
        ret match self.Builtin_dictionary.insert(item, true) {
            some(previous) => false, none => true
        };
    }

    // Return true only when an element was present.
    pub fn remove(mut self: Self, item: T) -> Bool {
        ret match self.Builtin_dictionary.remove(item) {
            some(previous) => true, none => false
        };
    }

    pub fn makeIterator(self: Self) -> Iter {
        let keys = self.Builtin_dictionary.keys();
        ret keys.makeIterator();
    }
}

pub fn set<T: Equatable + Hashable + Copyable>() -> Set<T> {
    ret new Set::<T> { Builtin_dictionary: dictionary::<T, Bool>() };
}
