# Swift-like Type System and Binary Operations in Real-Lang

## 1. Introduction and Goal

This document outlines the design principles for implementing a Swift-like type system and handling binary operations within the Real-Lang compiler. The primary goal is to achieve a robust, extensible, and performant type system that supports both value and reference semantics, while initially simplifying binary operation handling by treating them as method calls.

## 2. Core Principle: Binary Operations as Function Methods (Operator Overloading)

**Idea:** All binary operations (e.g., `+`, `-`, `*`, `/`, `==`, `<`, etc.) will initially be desugared and treated as calls to special "operator methods" defined on the types involved. This mirrors Swift's approach to operator overloading.

**Example:**

```real-lang
let result = a + b;
```

Will be semantically transformed into something equivalent to:

```real-lang
let result = a.plus(b); // Or a global function like `add(a, b)`
```

This approach offers several benefits:
*   **Extensibility:** Users can define custom behavior for operators on their own types.
*   **Consistency:** All operations, whether user-defined or built-in, pass through a similar function call mechanism.
*   **Simplification (Initial):** The code generation phase can uniformly handle function calls, deferring specific optimizations for primitive types.

**Future Optimizations:** Once the core system is in place, the compiler can introduce optimizations to recognize specific operator method calls (e.g., `Int.plus(Int)`) and directly emit corresponding LLVM IR instructions (`add i64`) instead of a function call, leading to highly optimized code for primitive types.

## 3. Type Representation in LLVM IR

Real-Lang will distinguish between value and reference types, influencing their LLVM IR representation.

### 3.1. Builtin Types (Compiler Primitives)

These are the lowest-level types, directly understood by the compiler and mapping directly to LLVM's primitive types. They are not directly exposed to the Real-Lang user but are used internally by the standard library.

*   **Representation:**
    *   `Builtin.IntN` (e.g., `Builtin.Int32`, `Builtin.Int64`): Maps to LLVM `iN` (e.g., `i32`, `i64`).
    *   `Builtin.FloatN` (e.g., `Builtin.Float32`, `Builtin.Float64`): Maps to LLVM `float`, `double`.
    *   `Builtin.Bool`: Maps to LLVM `i1`.
    *   `Builtin.RawPointer`: Maps to LLVM `i8*` or specific pointer types.

### 3.2. Value Types (Structs, Enums, Tuples)

These types are copied when assigned or passed. They are allocated on the stack or embedded directly within other data structures.

*   **Representation:**
    *   **Structs:** Map to LLVM `struct` types. Fields are laid out sequentially. Example: `struct Point { x: Int, y: Int }` -> `%{Point = type { i64, i64 }}` (assuming `Int` is `i64`).
    *   **Enums:** Represented as an LLVM `struct` containing a discriminator (tag) and a payload (union-like structure for associated values). Enums without associated values might be represented by an integer type.
    *   **Tuples:** Similar to anonymous structs, mapping to LLVM `struct` types.

### 3.3. Reference Types (Classes)

These types are passed by reference (pointer). Instances are allocated on the heap, and their lifetimes are managed by Automatic Reference Counting (ARC).

*   **Representation:**
    *   Map to LLVM **pointers** (e.g., `i8*` or a specific type like `%MyClass*`) to heap-allocated memory.
    *   The heap-allocated instance itself is an LLVM `struct` type. This struct will typically begin with:
        *   An `isa` pointer (to runtime type metadata).
        *   ARC reference counts.
        *   Followed by the class's stored properties.
    *   Operations like allocation (`new`), retain, and release will be lowered to calls to the Real-Lang runtime library.

### 3.4. Standard Library Types (e.g., `Int`, `Float`, `String`, `Array`)

These are Real-Lang structs that wrap `Builtin` types or manage complex data structures. They provide high-level functionality, methods, and conform to protocols.

*   **`Int`:** A Real-Lang `struct` that internally holds a `Builtin.Int64` (or appropriate size). Its operator methods (`plus`, `minus`, etc.) will operate on the underlying `Builtin.Int64`.
*   **`String`:** A Real-Lang `struct` managing a sequence of characters, likely backed by a `Builtin.RawPointer` to a heap-allocated buffer.
*   **`Array`:** A Real-Lang `struct` managing a `Builtin.RawPointer` to a contiguous buffer on the heap.

## 4. Compilation Flow for Binary Operations

### 4.1. Syntax (`syntax` module)

*   The parser (`grammar.lalrpop`) will recognize standard binary operators (e.g., `+`, `-`, `*`, `/`, `==`).
*   The Abstract Syntax Tree (AST) will represent these as `BinaryOperation` nodes, containing the operator token and left/right operands.

### 4.2. Semantic Analysis (`semantic` module)

*   **Type Resolution:** Determine the concrete types of the left and right operands.
*   **Operator Resolution:** Based on the operand types, resolve the `BinaryOperation` node into a specific "operator method" call. This involves looking up the appropriate `plus`, `minus`, etc., method on the `lhs` type (or a global operator function).
    *   For `Int + Int`, resolve to `Int.plus(Int) -> Int`.
    *   For custom types, resolve to the user-defined operator method.
*   **Desugaring:** Transform the `BinaryOperation` AST node into a `FunctionCall` AST node targeting the resolved operator method.

### 4.3. Intermediate Representation (IR) Generation (`ir` module)

*   The IR will represent the desugared binary operation as a standard function call instruction or node (e.g., `Call(target_function_id, [arg1, arg2])`).
*   The IR should carry sufficient type information for each value and function signature.

### 4.4. Code Generation (`codegen` module)

*   When encountering a `Call` instruction in the IR that corresponds to an operator method:
    *   **Standard Library Operators (e.g., `Int.plus`):** Emit an LLVM `call` instruction to the corresponding standard library function (e.g., `__real_lang_int_add`). These standard library functions will then perform the underlying LLVM primitive operations (`add i64`).
    *   **Custom Type Operators:** Emit an LLVM `call` instruction to the user-defined method.
*   **Type Translation:** Crucially, the codegen module must correctly translate Real-Lang types (structs, enums, classes) into their corresponding LLVM IR types (`struct`, `iN`, pointers).

## 5. Type Metadata

Real-Lang will generate type metadata for all types (structs, enums, classes, protocols). This metadata is essential for:

*   **Generics:** Enabling generic code to operate on types whose concrete form is only known at runtime.
*   **Dynamic Dispatch:** For class methods and protocol conformances.
*   **Reflection/Introspection:** Allowing runtime queries about types.
*   **ARC:** Providing layout information for memory management.

In LLVM IR, this metadata will typically be represented as global constants or dynamically constructed structures, passed implicitly to generic functions or accessed via `isa` pointers for classes.

## 6. Implementation Steps and Considerations

1.  **Define `Builtin` Types:** Establish the internal representation and mapping to LLVM types.
2.  **Standard Library `Int` (and others):** Implement `Int` as a Real-Lang struct wrapping `Builtin.Int64`. Define its operator methods (`plus`, `minus`, etc.) within the standard library.
3.  **Parser (`syntax`):** Ensure binary operators are correctly parsed into AST nodes.
4.  **Semantic Analyzer (`semantic`):** Implement the operator resolution and desugaring logic to transform binary operations into function calls.
5.  **IR (`ir`):** Ensure your IR can represent function calls with appropriate type information.
6.  **Codegen (`codegen`):** Implement the logic to emit LLVM `call` instructions for these operator methods. Handle the translation of Real-Lang types to LLVM types.
7.  **Runtime Library:** Develop a minimal runtime library (e.g., in Rust or C) to provide functions for ARC, string manipulation, and potentially the underlying primitive operations for standard library types.
8.  **Testing (`compiler-tests`):** Write comprehensive tests for all binary operations on `Int`, `Float`, and custom types to verify correct desugaring and LLVM IR generation. Inspect the generated LLVM IR to confirm the expected `call` instructions.

This guide provides a high-level roadmap. Each section will require detailed design and implementation within the respective compiler modules.