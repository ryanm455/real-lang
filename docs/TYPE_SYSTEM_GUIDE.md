# Types, literals and native values

## What happens to an integer literal?

Consider `let increment: Int = 1;` in [the box example](../examples/box.rl).

1. The parser records the literal and its source span. The [analyzer](../semantic/src/analyzer.rs) treats the integer literal as unresolved while it looks for an expected type.
2. The annotation resolves to the definition of [Int](../std/int.rl). The binding needs a value of that type. The analyzer converts the definition to an instance type and checks literal compatibility using `ExpressibleByIntegerLiteral`.
3. [Desugaring](../semantic/src/desugar.rs) calls the conforming type’s one-argument `init` with a public `Int` for integer literals or a public `Bool` for boolean literals. The initializer determines how to construct the value. In `number.value + increment`, the addition resolves to the operator supplied by `Int`. Its body calls `Builtin.int64_add`.
4. [Cranelift lowering](../codegen/src/func_translator.rs) emits integer addition for that builtin. The current backend represents a single-field record with the same machine value as its field.

This last rule also applies recursively. A `Box<Int>` and an `Int` both fit in an `i64`, but their source types and accessible fields differ.

| Source type | Current representation | Limit |
| --- | --- | --- |
| `Int` | `Builtin.Int64` → `i64` | The library currently defines only a small set of operations |
| `Bool` | `Builtin.Bool` → `i8` | Conditions target a `Bool` instance |
| `Box<Bool>` from the example | `i8` | Single-field representation |
| `Nil` in a return position | No return value | Cannot serve as a stored scalar |
| Tuples and multi-field structs | Aligned inline fields in declaration order | Internal calling convention only |

## Native value layout

The [layout calculator](../codegen/src/layout.rs) computes size, alignment and offsets for each specialized type. Each field starts at the next offset satisfying its alignment. The final size rounds up to the largest field alignment. For example, `(Bool, Int, Bool)` has offsets 0, 8 and 16 and occupies 24 bytes. Nested values occupy their full padded size. Empty structs occupy one byte. Recursive values with no finite size are rejected.

The [native backend](../codegen/src/func_translator.rs) keeps scalar wrappers in registers. For larger values it stores the fields inline in stack or global storage. It passes a pointer to a copy of each aggregate argument. For an aggregate result the caller passes a hidden first argument pointing to its own result slot. The callee writes the value there before returning. This keeps results valid after the callee exits.

This is an internal convention. The compiler rejects aggregate parameters and results in `extern` signatures until it implements target-specific C calling conventions. A struct’s own destructor runs before its owned fields are released in reverse declaration order. Tuples release their elements in reverse order.

The [backend mapping](../codegen/src/layout.rs) also recognizes `Builtin.Float64`. A complete user-facing `Float` implementation is still missing. The [String implementation](../std/string.rl) owns an `Array<Builtin.UInt8>`.

### Tagged enums

An enum has a one-byte tag in declaration order, starting at zero. The current limit is 256 cases. The [native layout](../codegen/src/layout.rs) aligns a single payload slot to the strictest case alignment, reserves enough space for the largest payload and rounds up the total size. A payload-free enum occupies one byte. On the tested 64-bit target, `Bool?` occupies two bytes and `Int?` occupies sixteen.

Only the active payload is live. [Match lowering](../codegen/src/func_translator/enums.rs) dispatches on the tag before reading a payload and saves the result before running arm cleanup. Copies of shared values test the tag before retaining nested buffers. An inactive field may contain stale bytes and must never be interpreted as a valid value.

## Copyability and cleanup

The [type store](../syntax/src/type_provider.rs) classifies a concrete value using its stored fields. Structs, tuples and enums inherit the most restrictive classification among their members. The compiler treats a library array as shared when its elements are copyable and move-only otherwise.

| Classification | Example | Assignment | Cleanup |
| --- | --- | --- | --- |
| Trivial | `(Int, Bool)` | Copy the inline value | None |
| Shared | `(String, Array<Int>)` | Copy inline fields and retain their buffers | Release each owned field |
| Move-only | A user type conforming to `Drop` | Transfer ownership | Run the destructor and release owned fields |

Replacing a mutable field evaluates the replacement before releasing the previous value. Copying a field out of a unique owner is allowed when that field is independently copyable. Moving a unique field out would leave the owner partially initialized and is rejected.

## Inference and coercion rules

An unannotated binding gets its type from its initializer. Integer and boolean literals default to `Int` and `Bool` when no context chooses another type. Once bound, a value keeps that type. A later call cannot reinterpret a previously bound integer as a different integer-literal type.

| Context | How the compiler checks the expression |
| --- | --- |
| Explicit binding, assignment or field initializer | Check the value against the declared destination type |
| Function or method call | Check arguments against parameter types. Check an instance receiver separately |
| Return | Use the enclosing function’s declared result. A missing result annotation means `Nil`. Every reachable path of a value-returning function must return |
| Binary operator | Resolve the operator method on the left operand and use its parameter and return types. A literal on the left can take its type from the right operand |
| Tuple literal | Check length and convert each element against its corresponding expected type |
| Generic function call | Use explicit type arguments, then a result context that determines every parameter, otherwise infer from arguments. Check bounds and coerce values against the specialized signature |
| Generic instance method | The receiver supplies the enclosing arguments. Infer method parameters from the arguments or specify them after `::` |
| Associated type | Resolve `C.Element` through the type chosen by `C`. During declaration checking, two independent collection parameters have distinct element types |
| Generic constructor | Use explicit arguments first, then the expected specialization, then infer from fields typed directly as a parameter |

The compiler accepts a literal when its target implements the matching literal protocol or expects the exact raw builtin representation. It rejects implicit conversions between already typed `Int` and `Bool` values. Unary minus currently expects `Int`, and logical negation expects `Bool`. General casts and ranking several overloads with the same name remain open work.

The [inference tests](../cli/tests/inference.rs) include an integer-literal initializer that adds one. A native C check verifies that passing `42` to a parameter of that type yields `43`. This catches a compiler that simply copies a literal into the first field.

## Why two equal-looking types can have different IDs

A [Type](../syntax/src/ty.rs) carries a source span and an external ID. [TypeStorage](../syntax/src/type_provider.rs) maps each external ID to an internal entry. Adding the same named type twice can yield two external IDs pointing at one entry. Resolving one occurrence redirects its ID. Copies of that ID observe the change.

For example, `let a = (1, true); let b: (Int, Bool) = a;` creates separate IDs for the initializer and the annotation. The analyzer defaults literals in an unannotated initializer before recording the binding. It resolves function signatures before checking calls so declaration order does not change the expected argument types.

`TypeStorage::resolved` follows the IDs in tuples and arrays to build immutable keys. Two occurrences of `(Int, Bool)` produce the same key, while `(Bool, Int)` and `(Int,)` produce different keys. Struct definitions and instances remain distinct and use their symbols for identity. The generic cache accepts only resolved keys. Inference variables and unresolved literals have no key.

[Type identity tests](../cli/tests/type_identity.rs) run through `--analyze-only`. These checks do not require a native tuple layout. Run them with `cargo test -p cli --test type_identity`.

## Design questions

See the [language design](LANGUAGE_DESIGN.md#agreed-ownership-direction) for the agreed direction for copying, mutation and cleanup.

- [Type identity and inference](https://github.com/ryanm455/real-lang/issues/1) — Which parts of a type are immutable after resolution? When should an unannotated literal default if a later use supplies an expected type?
- [Aggregate layout](https://github.com/ryanm455/real-lang/issues/3) — How should aggregate values cross foreign call boundaries on each target?
- [Ownership](https://github.com/ryanm455/real-lang/issues/5) — Buffers have a single owner today. Which operations should support sharing in a future copy-on-write implementation?

Reference counting is planned for shared buffers where needed. Classes and general runtime metadata remain open questions. The current compiler provides no general runtime contract for them.
