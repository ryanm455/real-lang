# Real Lang - Experimental Compiled Language

**Real Lang** is an educational compiler project exploring modern language design. It is currently **not production-ready** and should only be used for experimental purposes.

This project has been in development for many years (on and off) with the language it compiles to changing from LLVM IR, C++ to now Cranelift.

[Language design](docs/LANGUAGE_DESIGN.md) · [Syntax and examples](SYNTAX.md) · [Compiler pipeline](docs/COMPILER_DESIGN_NOTES.md) · [Type system](docs/TYPE_SYSTEM_GUIDE.md) · [Generics](docs/GENERICS_IMPLEMENTATION_PLAN.md)

## Running the compiler

Build from the repository root with Rust nightly. Native compilation on Linux requires GCC. The build embeds the top-level sources in [std](std/), so the resulting compiler works from any directory.

```sh
cargo run -p cli -- --analyze-only examples/collection.rl
cargo run -p cli -- --emit-ir examples/array.rl -o /tmp/real-array
/tmp/real-array
```

The examples exit silently. Start with [generic structs](examples/box.rl), [protocol constraints](examples/read.rl), [associated types](examples/collection.rl), [multi-field values](examples/pair.rl), [copying structs](examples/copy.rl) or [owned arrays](examples/array.rl).

```real-lang
let numbers = [41, 42];
let mut extended = numbers;
extended.append(43);
```

`numbers` still contains two elements. Both arrays share storage until `extended.append(43)` requests a writable buffer. See [arrays and strings](SYNTAX.md#arrays-and-strings) for ownership rules and limits.

## Testing

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --no-fail-fast
```

The [portable fixtures](compiler-tests/src/lib.rs) compile through the same frontend as the CLI. The [integration tests](cli/tests/) also run native Linux programs and check their results, bounds traps, IR output and destructor order. See [verification](docs/COMPILER_DESIGN_NOTES.md#verifying-changes) for focused checks.

## Project vision

Real aims to combine the readability of Python and TypeScript with static typing, native compilation and a Swift-inspired standard library written in Real. Everyday code should manage memory automatically without a tracing garbage collector.

The [language design](docs/LANGUAGE_DESIGN.md) records the agreed goals, ownership direction and open questions. The [syntax guide](SYNTAX.md) shows what works today.

## Open compiler work

The [issue tracker](https://github.com/ryanm455/real-lang/issues) records the original compiler milestones. Remaining design questions include longer-lived borrows, copyability constraints for generic functions, conditional moves and foreign calling conventions for aggregates.

## Contributing

This project is currently not accepting external contributions during core architecture redesign. The codebase may undergo radical changes.

---

> **Disclaimer**  
> Real Lang is a learning project. The syntax, semantics, and architecture are unstable and subject to dramatic changes. Not recommended for any production use.
