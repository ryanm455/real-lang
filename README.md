# Real Lang - Experimental Compiled Language

**Real Lang** is an educational compiler project exploring modern language design. It is currently **not production-ready** and should only be used for experimental purposes.

This project has been in development for many years (on and off) with the language it compiles to changing from LLVM IR, C++ to now Cranelift.

[Syntax and examples](SYNTAX.md) · [Compiler pipeline](docs/COMPILER_DESIGN_NOTES.md) · [Type system](docs/TYPE_SYSTEM_GUIDE.md) · [Generics](docs/GENERICS_IMPLEMENTATION_PLAN.md)

## Running the compiler

Run from the repository root so the CLI can find `std/`. The workspace uses Rust nightly via rustup. Native compilation on Linux requires GCC.

```sh
cargo run -p cli -- --parse-only test.rl
cargo run -p cli -- --analyze-only test.rl
cargo run -p cli -- examples/box.rl -o /tmp/real-box
/tmp/real-box
cargo test -p cli --test generics
```

The [box example](examples/box.rl) uses `Box<Int>` for a type and `new Box::<Int> { value: 42 }` for construction. It exits silently. The Linux integration test links a C function to verify the computed integer and boolean.

The CLI sends the transformed AST directly to Cranelift. The experimental `ir` crate consumes the AST and has no native backend yet. Single-field structs use the scalar representation of their field. Multi-field layout, generic functions, and the memory operations required by `Array<T>` remain unfinished. The larger `test.rl` exercises analysis and still uses unsupported global shadowing and tuples.

Run `cargo test --workspace --exclude compiler-tests` for unit and CLI tests. The older `compiler-tests` suite uses standalone inputs and target-specific Cranelift snapshots, including Apple ARM64 calling conventions. It still needs migration to the current language and standard library.

## Project Vision

A statically-typed, compiled language combining Python-like ergonomics with modern features from Swift/Rust. Current development priorities:

1. Achieve C-level functionality
2. Advance to C++-equivalent features
3. Implement Swift-inspired capabilities

## Open compiler work

The [issue tracker](https://github.com/ryanm455/real-lang/issues) records current limitations and ways to reproduce them. The main design questions are how types keep their identity during inference, how aggregates cross function boundaries, and who owns storage when a collection is copied. The design notes distinguish what the compiler does today from options still under discussion.

## Contributing

This project is currently not accepting external contributions during core architecture redesign. The codebase may undergo radical changes.

---

> **Disclaimer**  
> Real Lang is a learning project. The syntax, semantics, and architecture are unstable and subject to dramatic changes. Not recommended for any production use.
