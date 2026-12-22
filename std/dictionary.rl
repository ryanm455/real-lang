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
        let mask = capacity - 1;
        let mut slot = key.hash().bitAnd(mask);
        let mut remaining = capacity;
        while remaining > 0 {
            let index = self.Builtin_slots[slot];
            if index < 0 { ret slot; }
            if self.Builtin_keys[index] == key { ret slot; }
            slot = (slot + 1).bitAnd(mask);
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
        let mask = capacity - 1;
        let count = self.len();
        let mut index = 0;
        while index < count {
            let mut slot = self.Builtin_keys[index].hash().bitAnd(mask);
            while self.Builtin_slots[slot] >= 0 {
                slot = (slot + 1).bitAnd(mask);
            }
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
        let hole_start = self.Builtin_probe(key);
        let index = self.Builtin_slots[hole_start];
        if index < 0 { ret Optional.none(); }
        let value = self.Builtin_values.remove(index);
        self.Builtin_keys.remove(index);
        self.Builtin_slots[hole_start] = -1;
        let capacity = self.Builtin_slots.len();
        if index < self.len() {
            let mut s = 0;
            while s < capacity {
                let entry = self.Builtin_slots[s];
                if entry > index {
                    self.Builtin_slots[s] = entry - 1;
                }
                s = s + 1;
            }
        }
        // Backward-shift deletion preserves probe-chain invariants without a full rehash.
        let mask = capacity - 1;
        let mut hole = hole_start;
        let mut cursor = (hole + 1).bitAnd(mask);
        while true {
            let candidate = self.Builtin_slots[cursor];
            if candidate < 0 { break; }
            let home = self.Builtin_keys[candidate].hash().bitAnd(mask);
            // Move candidate into hole iff hole lies in [home, cursor) cyclically.
            if (hole - home).bitAnd(mask) < (cursor - home).bitAnd(mask) {
                self.Builtin_slots[hole] = candidate;
                self.Builtin_slots[cursor] = -1;
                hole = cursor;
            }
            cursor = (cursor + 1).bitAnd(mask);
        }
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
