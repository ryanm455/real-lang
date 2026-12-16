struct Array<T>: ExpressibleByArrayLiteral, Collection, Drop {
    type Element = T;

    let value: Builtin.RawPointer;
    let length: Int;
    let capacity: Int;

    pub fn init(ptr: Builtin.RawPointer, len: Int) -> Array<T> { // value will be native LLVM/Cranelift defined array.
        ret new Array::<T> { value: ptr, length: len, capacity: len };
    }

    pub fn init() -> Array<T> {
        ret new Array::<T> { value: Builtin.RawPointer(0), length: 0, capacity: 0 };
    }

    pub fn [](self: Array<T>, index: Int) -> Element {
        if index < 0 || index >= self.length {
            Builtin.trap("index out of bounds"); // or call panic
        }

        let elem_size = Builtin.sizeof(T);
        let byte_offset = index * elem_size;
        ret Builtin.load::<T>(self.value + byte_offset);
    }

    pub fn clone(self: Array<T>) -> Array<T> {
        if self.length == 0 {
            ret new Array::<T> { value: Builtin.RawPointer(0), length: 0, capacity: 0 };
        }
        let elem_size = Builtin.sizeof(T);
        let new_cap = self.length;
        let bytes = new_cap * elem_size;
        let new_ptr: Builtin.RawPointer = Builtin.malloc(bytes);
        Builtin.memcpy(new_ptr, self.value, bytes);
        ret new Array::<T> { value: new_ptr, length: self.length, capacity: new_cap };
    }

    pub fn drop(self: Array<T>) {
        if self.value != Builtin.RawPointer(0) {
            Builtin.free(self.value);
        }
    }

    pub fn push(self: Array<T>, item: T) -> Array<T> {
        let elem_size = Builtin.sizeof(T);

        // determine if we need to grow capacity
        let new_len = self.length + 1;
        let new_cap;
        if new_len > self.capacity {
            if self.capacity == 0 { new_cap = 1; } else { new_cap = self.capacity * 2; }
        } else {
            new_cap = self.capacity;
        }

        let new_bytes = new_cap * elem_size;

        // allocate new buffer
        let new_ptr: Builtin.RawPointer = Builtin.malloc(new_bytes);

        // copy existing elements
        if self.length > 0 {
            Builtin.memcpy(
                new_ptr,
                self.value,
                self.length * elem_size
            );
        }

        let write_offset = self.length * elem_size;
        let write_ptr = new_ptr + write_offset;
        Builtin.store::<T>(write_ptr, item);

        // return brand new array (old one remains intact)
        ret new Array::<T> {
            value: new_ptr,
            length: new_len,
            capacity: new_cap
        };
    }

    pub fn len(self: Array<T>) -> Int {
        ret self.length;
    }
}