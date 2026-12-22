# Native C ABI

`extern fn` declarations import a C symbol; `extern fn` with a body exports
one. The native pipeline still uses the existing internal convention for
ordinary Real functions. C and Real must agree on the symbol, parameter
types, result type, and layout **at the C boundary**. The compiler marshals
supported aggregates between Real's internal representation and the C calling
convention. Real may reorder fields to reduce internal padding; C fields
must still match the declared order. `sizeOf::<T>()` reports the Real inline
size, not C's `sizeof`. For example, the packed Real tuple
`(Bool, Int, Bool)` is 16 bytes on x86-64 Linux, but the corresponding
naturally aligned C struct takes 24 bytes and is outside the supported
aggregate subset.

Scalar arguments and scalar or `Nil` results still work. On **x86-64 Linux
(System V AMD64)**, the first supported aggregate subset is naturally aligned,
nonempty records and tuples of up to 16 bytes, made from `Int` (`int64_t`),
`Bool` (`_Bool`) and `Float` (`double`). Match field types, order, alignment
and offsets in C; a tuple is a C struct with its elements in order. Packed
structs and nonstandard integer widths are not interchangeable with Real types.

The compiler recursively classifies each occupied eightbyte. Integer and
boolean leaves use an INTEGER lane; an aligned double uses a full SSE lane.
These lanes use the System V integer and floating-point argument/return
register sequences. Padding is not read when marshalling: the compiler loads
only defined fields into each register and reconstructs fields on entry.
Each aggregate must fit entirely in the integer and SSE argument registers
remaining at that argument (six integer and eight SSE registers initially).
Scalar arguments may spill to the stack normally; there is no stack
aggregate fallback.

Managed and destructible values, tagged enums, empty aggregates,
aggregates larger than 16 bytes, aggregate mutation across the boundary
and aggregate calls on other targets are diagnosed rather than
silently using the internal ABI. This does not expose `Builtin` types, raw pointers, C variadics, platform-specific
struct extensions or Real function values. Call a C aggregate function directly
by name, or pass an ordinary Real wrapper that makes the named C call.

See the [System V AMD64 specification, parameter passing](https://gitlab.com/x86-psABIs/x86-64-ABI/-/blob/master/x86-64-ABI/low-level-sys-info.tex)
and the [two-way C test fixture](../cli/tests/fixtures/ffi.c).
