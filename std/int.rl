// std/int.rl

// This is a simplified representation.
// In a real scenario, Int would have many more methods and potentially
// different internal representations based on platform.

struct Int: ExpressibleByIntegerLiteral {
    // The underlying raw integer value.
    // This 'Builtin.Int64' is an internal compiler type, not directly exposed to users.
    // For now, we'll represent it as a field. The compiler will have special knowledge
    // of how to handle this 'Builtin' type.
    let value: Builtin.Int64; // This syntax is illustrative; actual Builtin access might differ.

    pub fn init(value: Builtin.Int64) -> Int {
        ret new Int { value: value };
    }

    // Operator overload for addition
    // This method will be called when '+' is used between two Int instances.
    pub fn +(self: Int, other: Int) -> Int {
        // The compiler will have special knowledge to translate this
        // into a direct LLVM 'add' instruction for Builtin.Int64.
        // For now, imagine this is a direct operation on the 'value' field.
        ret new Int { value: Builtin.int64_add(self.value, other.value) };
    }

    // Add other binary operations (minus, times, divided_by, etc.) here
    // pub fn minus(self: Int, other: Int) -> Int { ... }
    // pub fn equals(self: Int, other: Int) -> Bool { ... }

   fn drop(self: Int) -> Nil {
        34;
    }
}
