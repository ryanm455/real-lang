# Generics Implementation Plan

This document outlines the proposed strategy for implementing generics in the Real-Lang compiler, based on the existing two-phase design (Semantic Analysis and Code Generation).

## Core Approach: Monomorphization

The implementation will use **monomorphization**, which is the process of creating a specialized version of a generic function or struct for each concrete type it's used with. This approach fits well with the compiler's current design, where the semantic analyzer works with high-level types and the code generator works with concrete, low-level types.

## Implementation Steps

### 1. Update the AST (`syntax` crate)

The Abstract Syntax Tree will be extended to represent generic constructs.

-   **`GenericParamList`:** A new AST node to represent a list of generic parameters, like `<T, U>`.
-   **`GenericArgList`:** A new AST node to represent a list of concrete generic arguments, like `<i32, string>`.
-   **`Function` and `Struct` nodes:** These AST nodes will be modified to include an optional `generic_params` field to hold the `GenericParamList`.
-   **`Type` node:** The `Type` enum will be updated to include a variant for generic parameters, such as `Type::Generic("T")`.

### 2. Update Semantic Analysis (`semantic` crate)

The semantic analyzer will be responsible for instantiating and type-checking generic code.

-   **Parsing and Storing Generics:** When the analyzer encounters a generic function or struct, it will not type-check its body immediately. Instead, it will store the generic definition, including its generic parameters and unbound body, in a special scope or table.
-   **Instantiation on Use:** When a generic function is called (e.g., `max<i32>(a, b)`) or a generic struct is instantiated, the analyzer will perform the following steps:
    1.  **Create a Copy:** It will create a new, non-generic copy of the function or struct's AST.
    2.  **Substitution:** It will traverse the new AST and substitute all occurrences of the generic parameters (e.g., `T`) with the provided concrete types (e.g., `i32`).
    3.  **Type Check:** It will then type-check this new, fully-concrete AST as if it were a regular, non-generic piece of code.
    4.  **Queue for Codegen:** If the type check is successful, the analyzer will add the newly generated concrete function/struct to the list of items to be passed to the code generator.

### 3. Update Code Generation (`codegen` crate)

The code generator will require minimal changes.

-   **Receiving Concrete Code:** The code generator will receive a list of monomorphized (fully concrete) functions and structs from the semantic analyzer. For example, it will see `max_i32` and `max_f64` as two independent functions.
-   **No Generic Logic Needed:** The code generator will not need any special logic to handle generics itself. It will generate code for the monomorphized items just as it does for any other non-generic code.

This approach leverages the existing separation of concerns in the compiler, placing the complexity of generics within the semantic analysis phase and keeping the code generator simple and efficient.
