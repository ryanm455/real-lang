# Types, literals and native values

## What happens to an integer literal?

Consider `let increment: Int = 1;` in [the box example](../examples/box.rl).

1. The parser records the literal and its source span. The [analyzer](../semantic/src/analyzer.rs) treats the integer literal as unresolved while it looks for an expected type.
2. The annotation resolves to the definition of [Int](../std/int.rl). The binding needs a value of that type. The analyzer converts the definition to an instance type and checks literal compatibility using `ExpressibleByIntegerLiteral`.
3. [Desugaring](../semantic/src/desugar.rs) produces a record containing the raw value. In `number.value + increment`, the addition resolves to the operator supplied by `Int`. Its body calls `Builtin.int64_add`.
4. [Cranelift lowering](../codegen/src/func_translator.rs) emits integer addition for that builtin. The current backend represents a single-field record with the same machine value as its field.

This last rule also applies recursively. A `Box<Int>` and an `Int` both fit in an `i64`, but their source types and accessible fields differ.

| Source type | Current representation | Limit |
| --- | --- | --- |
| `Int` | `Builtin.Int64` → `i64` | The library currently defines only a small set of operations |
| `Bool` | `Builtin.Bool` → `i8` | Conditions target a `Bool` instance |
| `Box<Bool>` from the example | `i8` | Single-field representation |
| `Nil` in a return position | No return value | Cannot serve as a stored scalar |
| Tuples and multi-field structs | No general native layout | Some uses pass analysis |

The [backend mapping](../codegen/src/lib.rs) also recognizes `Builtin.Float64`. A complete user-facing `Float` implementation is still missing. The [String declaration](../std/string.rl) is a placeholder.

## Why two equal-looking types can have different IDs

A [Type](../syntax/src/ty.rs) carries a source span and an external ID. [TypeStorage](../syntax/src/type_provider.rs) maps each external ID to an internal entry. Adding the same named type twice can yield two external IDs pointing at one entry. Resolving one occurrence redirects its ID. Copies of that ID observe the change.

This matters when cloning a generic body. Reusing a mutable ID can let one specialization affect the next. Conversely, comparing occurrence IDs can make equivalent types appear different. The current specialization cache compares resolved argument kinds, but nested types can still contain occurrence IDs.

## Design questions

See the [language design](LANGUAGE_DESIGN.md#agreed-ownership-direction) for the agreed direction for copying, mutation and cleanup.

- [Type identity and inference](https://github.com/ryanm455/real-lang/issues/1) — Which parts of a type are immutable after resolution? When should an unannotated literal default if a later use supplies an expected type?
- [Aggregate layout](https://github.com/ryanm455/real-lang/issues/3) — How should a struct containing an integer and a boolean be aligned, passed and returned? A returned value must remain valid after the callee exits.
- [Ownership](https://github.com/ryanm455/real-lang/issues/5) — If two bindings refer to the same array buffer, which operation copies, transfers or shares storage? That decision determines when a drop is safe.

Reference counting is planned for shared buffers where needed. Classes and general runtime metadata remain open questions. The current compiler provides no general runtime contract for them.
