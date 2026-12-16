
# Compiler Design Notes: Standard Library and Type System

This document outlines the design philosophy for how the Real-Lang compiler interacts with its standard library, drawing inspiration from modern languages like Swift.

## The Core Problem

How does a compiler grant special privileges and understanding to types like `Int` and `Bool` when their definitions are just regular `struct`s in the standard library, written in the language itself? For example, how does an `if` statement *know* that its condition must be a `Bool` struct, and how does that high-level struct get "unwrapped" into a low-level machine instruction for a conditional branch?

The solution is a two-phase system that separates the concerns of **semantic correctness** from **code generation efficiency**.

---

### Phase 1: Semantic Analysis (The "Public API" Phase)

In this phase, the compiler's only goal is to verify that the code is **correct and type-safe** according to the language's rules. It operates exclusively on high-level, user-facing types.

1.  **The Code:** The programmer writes `if a == b`.
2.  **Type Checking `==`:** The compiler resolves the `==` operator. For two `Int` variables, this resolves to the `==(lhs: Int, rhs: Int) -> Bool` function defined on the `Int` struct.
3.  **The Result:** The compiler determines that the expression `a == b` produces a value of type **`Bool` (the struct)**.
4.  **Type Checking `if`:** The compiler then checks the `if` statement. It has a rule: "The condition of an `if` must be a type that fulfills a specific contract." In a protocol-based system, this rule would be: "The condition's type must conform to the `BooleanLiteralConvertible` protocol."
5.  **Verification:** The compiler checks the definition of the `Bool` struct in the standard library and confirms that it is marked as conforming to this protocol. The code is deemed valid.

At the end of this phase, the compiler has a fully type-checked Abstract Syntax Tree (AST). The code is proven correct, but it's still represented in high-level terms like "call the `==` function" and "use the resulting `Bool` struct."

---

### Phase 2: Code Generation (The "Engine Room" Phase)

In this phase, the compiler's goal is to generate the fastest, most efficient machine code possible. It "unwraps" the high-level struct abstractions to get to the primitive, low-level values they contain.

1.  **The AST:** The code generator receives the verified AST from Phase 1.
2.  **Seeing `a == b`:** It sees the expression `a == b`, which is typed as the `Bool` struct.
3.  **Special Knowledge:** The code generator has **hardcoded, special knowledge** about the standard library. It knows:
    *   The `Int` struct is just a wrapper around a `Builtin.Int64`.
    *   The `Bool` struct is just a wrapper around a `Builtin.i1` (a single-bit integer).
    *   The `==(lhs: Int, rhs: Int)` function can be replaced with a single CPU instruction.
4.  **Optimization and "Unwrapping":** Instead of generating a real function call, the compiler emits optimized, low-level instructions:
    *   It extracts the raw `Builtin.Int64` value directly from the `a` and `b` variables.
    *   It emits a single, primitive `integer_compare_equal` instruction.
    *   This instruction produces a **`Builtin.i1`**—the raw, machine-level boolean value.
5.  **Generating the `if`:** The code generator sees the `if` statement. It doesn't work with the `Bool` struct at all. It emits a `cond_br` (conditional branch) instruction that operates directly on the primitive `Builtin.i1` value.

---

## Conclusion for Real-Lang

This two-phase approach is the ideal model.

-   **Semantic Analysis** should work with `StandardLibraryType` and `CompositeType`. This keeps the type-checking logic clean and focused on correctness.
-   **Code Generation** is the phase responsible for "unwrapping" these high-level types into their `BuiltinType` equivalents to produce efficient machine code.

Trying to force semantic analysis to work with `BuiltinType`s for user-level operations like `if` conditions would break the language's abstractions and lead to a confusing and inconsistent type system. The `can_coerce` function is the wrong tool for this; coercion is a user-visible type conversion, while this unwrapping is a hidden compiler optimization.
