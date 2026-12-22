// Dense key/value arrays preserve insertion order. The bucket table stores
// dense indices, not owned values. -1 marks an empty bucket.
struct Dictionary<K: Equatable + Hashable + Copyable, V> {
    type Element = DictionaryEntry<K, V>;
    type Iter = DictionaryIterator<K, V>;

    let mut Builtin_keys: Array<K>;
    let mut Builtin_values: Array<V>;
    let mut Builtin_slots: Array<Int>;

    pub fn len(self: Self) -> Int { ret self.Builtin_keys.len(); }

    pub fn keys(self: Self) -> Array<K> { ret self.Builtin_keys.clone(); }

    pub fn Builtin_probe(self: Self, key: K) -> Int {
        let capacity = self.Builtin_slots.len();
        let mut slot = key.hash() % capacity;
        if slot < 0 { slot = slot + capacity; }
        let mut remaining = capacity;
        while remaining > 0 {
            let index = self.Builtin_slots[slot];
            if index < 0 { ret slot; }
            if self.Builtin_keys[index] == key { ret slot; }
            slot = slot + 1;
            if slot == capacity { slot = 0; }
            remaining = remaining - 1;
        }
        // Growth always leaves empty buckets. Fail through a checked index
        // rather than spinning if this invariant is broken internally.
        ret capacity;
    }

    pub fn Builtin_rehash(mut self: Self, capacity: Int) {
        if capacity != self.Builtin_slots.len() {
            self.Builtin_slots = Builtin_dictionarySlots(capacity);
        } else {
            let mut empty = 0;
            while empty < capacity {
                self.Builtin_slots[empty] = -1;
                empty = empty + 1;
            }
        }
        let mut index = 0;
        while index < self.len() {
            let slot = self.Builtin_probe(self.Builtin_keys[index]);
            self.Builtin_slots[slot] = index;
            index = index + 1;
        }
    }

    pub fn containsKey(self: Self, key: K) -> Bool {
        ret self.Builtin_slots[self.Builtin_probe(key)] >= 0;
    }

    pub fn insert(mut self: Self, key: K, consuming value: V) -> V? {
        let mut slot = self.Builtin_probe(key);
        let found = self.Builtin_slots[slot];
        if found >= 0 {
            let previous = self.Builtin_values.Builtin_replaceAt(found, value);
            ret Optional.some(previous);
        }
        let capacity = self.Builtin_slots.len();
        let index = self.len();
        if index >= capacity - capacity / 4 {
            self.Builtin_rehash(capacity * 2);
            slot = self.Builtin_probe(key);
        }
        self.Builtin_keys.append(key);
        self.Builtin_values.append(value);
        self.Builtin_slots[slot] = index;
        ret Optional.none();
    }

    pub fn remove(mut self: Self, key: K) -> V? {
        let index = self.Builtin_slots[self.Builtin_probe(key)];
        if index < 0 { ret Optional.none(); }
        let value = self.Builtin_values.remove(index);
        self.Builtin_keys.remove(index);
        // Removal shifts dense indices and must not leave probe-chain gaps.
        let capacity = self.Builtin_slots.len();
        self.Builtin_rehash(capacity);
        ret Optional.some(value);
    }

    impl Iterable where V: Copyable {
        pub fn get(self: Self, key: K) -> V? {
            let index = self.Builtin_slots[self.Builtin_probe(key)];
            if index < 0 { ret Optional.none(); }
            ret Optional.some(self.Builtin_values[index]);
        }

        pub fn makeIterator(self: Self) -> Iter {
            ret new DictionaryIterator::<K, V> {
                Builtin_keys: self.Builtin_keys.makeIterator(),
                Builtin_values: self.Builtin_values.makeIterator()
            };
        }
    }
}

struct DictionaryEntry<K, V> {
    let key: K;
    let value: V;
}

struct DictionaryIterator<K: Copyable, V> {
    type Element = DictionaryEntry<K, V>;

    let mut Builtin_keys: ArrayIterator<K>;
    let mut Builtin_values: ArrayIterator<V>;

    impl Iterator where V: Copyable {
        pub fn hasNext(self: Self) -> Bool { ret self.Builtin_keys.hasNext(); }

        pub fn next(mut self: Self) -> Element {
            let key = self.Builtin_keys.next();
            let value = self.Builtin_values.next();
            ret new DictionaryEntry::<K,V> { key: key, value: value };
        }
    }
}

fn Builtin_dictionarySlots(capacity: Int) -> Array<Int> {
    let mut slots: Array<Int> = [];
    slots.reserve(capacity);
    while slots.len() < capacity { slots.append(-1); }
    ret slots;
}

pub fn dictionary<K: Equatable + Hashable + Copyable, V>() -> Dictionary<K, V> {
    let keys: Array<K> = [];
    let values: Array<V> = [];
    ret new Dictionary::<K,V> {
        Builtin_keys: keys,
        Builtin_values: values,
        Builtin_slots: Builtin_dictionarySlots(8)
    };
}
