# Compiler pipeline

Start with [the box example](../examples/box.rl). Run these commands from the repository root to find the first stage where a program fails.

| Command | Last stage reached |
| --- | --- |
| `cargo run -p cli -- --parse-only examples/box.rl` | Parse the library and input into a combined syntax tree |
| `cargo run -p cli -- --analyze-only examples/box.rl` | Analyze types, desugar, insert cleanup and print the resulting tree |
| `cargo run -p cli -- --emit-ir examples/box.rl -o /tmp/real-box` | Generate Cranelift IR, write it to `/tmp/real-box.ll`, and link the executable |
| `/tmp/real-box` | Run the program |

The historical `.ll` extension can be misleading. The file contains Cranelift's textual output. The numeric IDs in the syntax tree refer to entries in the current compilation's type store.

## Following a compilation

1. [The CLI](../cli/src/main.rs) reads the `.rl` files under `std/` and then the input. Each parse passes the same type store on to the next file. Standard library declarations enter the combined tree before user code.
2. [Semantic analysis](../semantic/src/analyzer.rs) registers names, populates members, checks expressions, resolves operators into typed method calls and specializes generic structs and top-level functions on demand. The [declaration checker](GENERICS_IMPLEMENTATION_PLAN.md#checking-a-generic-function-declaration) checks unused generic functions, struct methods and protocol conformances against their declared bounds. Subscripts follow the same checking and lowering path as calls to the `[]` method.
3. [Desugaring](../semantic/src/desugar.rs) rewrites constructors into records, invokes literal initializers and lowers method calls to ordinary calls. The [ownership pass](../semantic/src/ownership.rs) then tracks each binding through lexical scopes, checks moves and inserts destructor calls. It gives shadowed bindings distinct symbols before hoisting.
4. [Main hoisting](../semantic/src/hoisting_main.rs) moves top-level execution into a generated entry point. [Lambda lifting](../semantic/src/lambda_lift.rs) moves functions to module scope and rewrites calls.
5. [Code generation](../codegen/src/compiler.rs) receives the transformed syntax tree and its type store, declares symbols and compiles functions into an object file. On Linux the CLI invokes GCC to link it.

## Why the experimental IR is separate

The [experimental transform](../ir/src/transform.rs) drains its input tree and function bodies. Calling it before the AST-based backend left Cranelift with an empty module, so the linker could not find `main`. The CLI currently goes straight to Cranelift.

[Issue #2](https://github.com/ryanm455/real-lang/issues/2) tracks the architectural choice. A dedicated IR could centralize control flow, layout and drop decisions if the backend consumes it. Keeping the current path avoids maintaining two lowerings while those rules are changing. A useful test for either choice is that requesting an IR dump preserves program behavior.

## Verifying changes

The [CLI tests](../cli/tests/generics.rs) compile through the real driver with the bundled library. The older [snapshot harness](../compiler-tests/src/lib.rs) parses standalone files. Its expected output includes target calling conventions and symbol names. [Issue #7](https://github.com/ryanm455/real-lang/issues/7) tracks migration. Check the actual behavior before refreshing a snapshot.
