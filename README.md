# Real Lang - Experimental Compiled Language

**Real Lang** is an educational compiler project exploring modern language design. It is currently **not production-ready** and should only be used for experimental purposes.

This project has been in development for many years (on and off) with the language it compiles to changing from LLVM IR, C++ to now Cranelift.

[Language design](docs/LANGUAGE_DESIGN.md) · [Syntax and examples](SYNTAX.md) · [Compiler pipeline](docs/COMPILER_DESIGN_NOTES.md) · [Type system](docs/TYPE_SYSTEM_GUIDE.md) · [Generics](docs/GENERICS_IMPLEMENTATION_PLAN.md)

## Running the compiler

Build from the repository root with Rust nightly. Native compilation uses the platform C toolchain (GCC on Linux or Xcode Command Line Tools on macOS). The build embeds the top-level sources in [std](std/), so the resulting compiler works from any directory. The entry file can also [import declarations from other files](SYNTAX.md#modules). To build a local package with a manifest and lock, see [local packages](docs/PACKAGES.md).

```sh
cargo run -p cli -- --analyze-only examples/collection.rl
cargo run -p cli -- --emit-ir examples/array.rl -o /tmp/real-array
/tmp/real-array
cargo run -p cli -- examples/greeting.rl -o /tmp/real-greeting
/tmp/real-greeting
cargo run -p cli -- examples/greet-users.rl -o /tmp/real-greet-users
/tmp/real-greet-users
```

The [greeting example](examples/greeting.rl) prints `Hello, Zoë (29)!` using [string interpolation and print](SYNTAX.md#strings-interpolation-and-output). The [enum example](examples/enums.rl) handles a missing name with `String?` and `match`. Other examples cover [generic structs](examples/box.rl), [protocol constraints](examples/read.rl), [copyability bounds](examples/copyable.rl), [associated types](examples/collection.rl), [multi-field values](examples/pair.rl), [copying structs](examples/copy.rl) or [owned arrays](examples/array.rl).

```real-lang
let numbers = [41, 42];
let mut extended = numbers;
extended.append(43);
```

`numbers` still contains two elements. Both arrays share storage until `extended.append(43)` requests a writable buffer. See [arrays and strings](SYNTAX.md#arrays-and-strings) for ownership rules and limits.

The [user-list example](examples/greet-users.rl) runs the same `for-in` loop over an empty array and a list of users. It skips Lin (17), includes Zoë (18), and prints these lines without a C fixture:

```text
Hello, Ada!
Hello, Zoë!
```

Use `--emit-mir` during compilation to write the compiler's mid-level
control-flow IR next to the executable. For a reference build, add
`--no-mir-opt` to skip MIR optimisation without changing the Cranelift
optimisation level selected by `-O`:

```sh
cargo run -p cli -- -O speed --emit-mir examples/array.rl -o /tmp/real-array-opt
cargo run -p cli -- -O speed --no-mir-opt --emit-mir examples/array.rl -o /tmp/real-array-reference
```

Generate a public [API reference](docs/API_DOCUMENTATION.md) with `--emit-docs`.

## Testing

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --no-fail-fast
```

The [portable fixtures](compiler-tests/src/lib.rs) use the same frontend as the CLI. The [integration tests](cli/tests/) exercise native programs on Linux and Apple Silicon macOS. Linux also runs the platform-specific C aggregate ABI and allocation-instrumentation tests. See [verification](docs/COMPILER_DESIGN_NOTES.md#verifying-changes) for focused checks.

## Project vision

Real aims to combine the readability of Python and TypeScript with static typing, native compilation and a Swift-inspired standard library written in Real. Everyday code should manage memory automatically without a tracing garbage collector.

The [language design](docs/LANGUAGE_DESIGN.md) records the agreed goals, ownership direction and open questions. The [syntax guide](SYNTAX.md) shows what works today.

## Roadmap

See the [agent-first roadmap](docs/AGENT_FIRST_ROADMAP.md) for diagnostics, proposed syntax, and how to measure tested-edit cost.

Follow the [GitHub roadmap](https://github.com/ryanm455/real-lang/issues/8) for live status and acceptance criteria. The runnable language milestones below and [generic copyability and builtin isolation](https://github.com/ryanm455/real-lang/issues/27) are complete on `cranelift`. The runnable greeting builds on [loop control and expression evaluation](https://github.com/ryanm455/real-lang/issues/13) and [iteration](https://github.com/ryanm455/real-lang/issues/14).

**Runnable milestone** — [greet-users.rl](examples/greet-users.rl) loops over users, filters by age and prints a greeting with each matching name, entirely in Real.

| Order | Milestone | What it enables |
| --- | --- | --- |
| 1 ✓ | [Associated type constraints and conditional conformance](https://github.com/ryanm455/real-lang/issues/9) | Require operations on collection elements |
| 2 ✓ | [Equatable, Comparable and Describable](https://github.com/ryanm455/real-lang/issues/10) | Compare and describe values in generic code |
| 3 ✓ | [Strings, interpolation and print](https://github.com/ryanm455/real-lang/issues/11) | Print formatted output without a C fixture |
| 4 ✓ | [Enums, optionals and pattern matching](https://github.com/ryanm455/real-lang/issues/12) | Represent missing values and check every case |
| 5 ✓ | [Iterators, ranges and for-in loops](https://github.com/ryanm455/real-lang/issues/14) | Traverse standard and user-defined collections |
| 6 ✓ | [Array operations](https://github.com/ryanm455/real-lang/issues/15) | Search, insert, remove, pop and slice |
| 7 ✓ | [Closures and higher-order functions](https://github.com/ryanm455/real-lang/issues/16) | Use map, filter and reduce |
| 8 ✓ | [Hashable, Dictionary and Set](https://github.com/ryanm455/real-lang/issues/17) | Look up values by key and track membership |
| 9 ✓ | [Result and recoverable errors](https://github.com/ryanm455/real-lang/issues/18) | Handle and propagate failures |
| 10 ✓ | [Modules and imports](https://github.com/ryanm455/real-lang/issues/19) | Build multi-file programs |

### Supporting work

- **Language** — [loop control and expression evaluation](https://github.com/ryanm455/real-lang/issues/13), [borrowing and cleanup](https://github.com/ryanm455/real-lang/issues/20), [generic type aliases](https://github.com/ryanm455/real-lang/issues/26).
- **Standard library** — [numbers, booleans and math](https://github.com/ryanm455/real-lang/issues/21), [console input and file IO](https://github.com/ryanm455/real-lang/issues/24).
- **Compiler** — [foreign calling conventions](https://github.com/ryanm455/real-lang/issues/22), [diagnostics, fuzzing and performance tests](https://github.com/ryanm455/real-lang/issues/23).
- **Developer tools** — [local packages](docs/PACKAGES.md), [public API documentation](docs/API_DOCUMENTATION.md), and [native language tests](https://github.com/ryanm455/real-lang/issues/33) are available in the source compiler.
- **Deferred** — the [source formatter](https://github.com/ryanm455/real-lang/issues/30) and [language server/editor integration](https://github.com/ryanm455/real-lang/issues/31) remain follow-up work under the [tooling roadmap](https://github.com/ryanm455/real-lang/issues/25).

When priorities change, update this overview and the GitHub checklist together. Record completion evidence on the individual issues.

## Contributing

This project is currently not accepting external contributions during core architecture redesign. The codebase may undergo radical changes.

---

> **Disclaimer**  
> Real Lang is a learning project. The syntax, semantics, and architecture are unstable and subject to dramatic changes. Not recommended for any production use.
