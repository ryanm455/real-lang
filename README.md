# Real Lang - Experimental Compiled Language

**Real Lang** is an educational compiler project exploring modern language design. It is currently **not production-ready** and should only be used for experimental purposes.

This project has been in development for many years (on and off) with the language it compiles to changing from LLVM IR, C++ to now Cranelift.

[Language design](docs/LANGUAGE_DESIGN.md) · [Syntax and examples](SYNTAX.md) · [Compiler pipeline](docs/COMPILER_DESIGN_NOTES.md) · [Type system](docs/TYPE_SYSTEM_GUIDE.md) · [Generics](docs/GENERICS_IMPLEMENTATION_PLAN.md)

## Running the compiler

Run from the repository root so the CLI can find `std/`. The workspace uses Rust nightly via rustup. Native compilation on Linux requires GCC.

```sh
cargo run -p cli -- --parse-only test.rl
cargo run -p cli -- --analyze-only test.rl
cargo run -p cli -- --analyze-only examples/collection.rl
cargo run -p cli -- examples/box.rl -o /tmp/real-box
/tmp/real-box
cargo test -p cli --test generics --test inference
cargo test -p cli --test ownership
```

The [box example](examples/box.rl) uses `Box<Int>` for a type and `new Box::<Int> { value: 42 }` for construction. It exits silently. The Linux integration test links a C function to verify the computed integer and boolean.

The CLI sends the transformed AST directly to Cranelift. The experimental `ir` crate consumes the AST and has no native backend yet. Single-field structs use the scalar representation of their field. [Generic functions](examples/read.rl) specialize at compile time and support explicit protocol constraints. The [collection example](examples/collection.rl) uses associated types and subscript methods. The [Array draft](std/drafts/array.rl) still needs multi-field layout and memory operations. The CLI loads only the top-level `.rl` files in `std/`. The larger `test.rl` passes analysis. Native compilation stops at tuple layout.

Run `cargo test --workspace --exclude compiler-tests` for unit and CLI tests. The older `compiler-tests` suite uses standalone inputs and target-specific Cranelift snapshots, including Apple ARM64 calling conventions. It still needs migration to the current language and standard library.

The [ownership pass](semantic/src/ownership.rs) treats structs that explicitly conform to `Drop` as unique resources. The [ownership tests](cli/tests/ownership.rs) check moves and borrowing, and use a C fixture on Linux to verify the order of reads and destructor calls.

## Project vision

Real aims to combine the readability of Python and TypeScript with static typing, native compilation and a Swift-inspired standard library written in Real. Everyday code should manage memory automatically without a tracing garbage collector.

The [language design](docs/LANGUAGE_DESIGN.md) records the agreed goals, ownership direction and open questions. The [syntax guide](SYNTAX.md) shows what works today.

## Open compiler work

The [issue tracker](https://github.com/ryanm455/real-lang/issues) records current limitations and ways to reproduce them. The main design questions are how types keep their identity during inference, how aggregates cross function boundaries, and who owns storage when a collection is copied. The design notes distinguish what the compiler does today from options still under discussion.

## Contributing

This project is currently not accepting external contributions during core architecture redesign. The codebase may undergo radical changes.

---

> **Disclaimer**  
> Real Lang is a learning project. The syntax, semantics, and architecture are unstable and subject to dramatic changes. Not recommended for any production use.
