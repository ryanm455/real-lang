# Compiler pipeline

Start with [the box example](../examples/box.rl). Run these commands from the repository root to find the first stage where a program fails.

| Command | Last stage reached |
| --- | --- |
| `cargo run -p cli -- --parse-only examples/box.rl` | Parse the library and reachable user modules into a combined syntax tree |
| `cargo run -p cli -- --analyze-only examples/box.rl` | Analyze types, desugar, insert cleanup and print the resulting tree |
| `cargo run -p cli -- --emit-ir examples/box.rl -o /tmp/real-box` | Generate Cranelift IR, write it to `/tmp/real-box.ll`, and link the executable |
| `/tmp/real-box` | Run the program |

The historical `.ll` extension can be misleading. The file contains Cranelift's textual output. The numeric IDs in the syntax tree refer to entries in the current compilation's type store.

## Following a compilation

1. [The CLI](../cli/src/main.rs) parses embedded library sources first, then [loads the entry file’s import graph](../cli/src/modules.rs). All parses share a type store. The [module binding pass](../syntax/src/modules.rs) gives each imported module’s declarations a distinct internal identity and rewrites only visible source references. File spans are preserved, and embedded-source provenance is tracked independently of the entry file.
2. [Declaration analysis](../semantic/src/analyzer/declarations.rs) registers names and populates signatures and members. [Expression analysis](../semantic/src/analyzer.rs) checks expressions, resolves operators into typed method calls and specializes generic structs and top-level functions on demand. The [declaration checker](GENERICS_IMPLEMENTATION_PLAN.md#checking-a-generic-function-declaration) checks unused generic functions, struct methods and protocol conformances against their declared bounds. Subscript reads resolve to `[]` and indexed assignments to `[]=`. Both use ordinary method checking.
3. [Desugaring](../semantic/src/desugar.rs) rewrites constructors into records, invokes literal initializers and lowers method calls to ordinary calls. The [ownership pass](../semantic/src/ownership.rs) then tracks each binding through lexical scopes, checks moves and inserts destructor calls. It gives shadowed bindings distinct symbols before hoisting.
4. [Main hoisting](../semantic/src/hoisting_main.rs) moves top-level execution into a generated entry point. [Lambda lifting](../semantic/src/lambda_lift.rs) moves functions to module scope and rewrites calls.
5. [Code generation](../codegen/src/compiler.rs) receives the transformed syntax tree and its type store, declares symbols and compiles functions into an object file. On Linux the CLI invokes GCC to link it.

## Borrowing across native calls

The ownership pass checks arguments left to right. It reserves a mutable argument while evaluating later arguments, then ends the loan at the call boundary. Nested reads may finish before mutation. A borrowed array subscript keeps its root array protected when passed to a function. Consuming an owner transfers its cleanup to the receiving parameter.

The [parser](../syntax/src/grammar.lalrpop) lowers interpolation to ordinary concatenation and `stringify` calls using the same [expression constructors](../syntax/src/ast.rs) as handwritten code. The standard library implements formatting and [print](../std/print.rl) in Real. Only the byte output operation calls the host runtime.

A literal describes the source expression. A temporary describes the lifetime of an evaluated value. For example, `print("hello")` and `print(makeGreeting())` both borrow an owned result. Ownership lowering marks that argument with `Temporary`, a fresh local and the same field cleanup used for named bindings. Code generation binds it when its argument is evaluated and runs cleanup after the call. Hoisting the argument to the enclosing statement could reorder effects or move evaluation outside a loop. Calls returning a borrow still require an owner that survives the call.

Mutable aggregate arguments pass their storage address. For a scalar the caller supplies a temporary slot, the callee writes it on each return, and the caller updates the original binding. The [allocation fixture](../cli/tests/fixtures/allocations.c) wraps malloc and free at link time to count actual buffer growth and cleanup.

## Buffer lifetime

A native allocation starts with an eight-byte owner count. The storage pointer addresses the first element after that header. Literals start with one owner, including empty arrays. The ownership pass inserts a copy expression when an existing shared value is needed as an owned result. Native lowering evaluates its source once, copies the inline bytes and retains every buffer pointer at the offsets recorded by the layout. Fresh results already own their reference. The final release destroys initialized elements in reverse order and frees the allocation.

The [library](../std/array.rl) chooses between relocation and duplication. Unique growth transfers the initialized bytes without destroying the relocated elements. Detaching a shared buffer retains the buffers held by each live element, including fields nested in structs and tuples. A buffer of unique resources can only relocate. The [driver tests](../cli/tests/driver.rs) check allocation and release counts for both growth and detachment.

## Why the experimental IR is separate

The native compiler lowers the typed AST directly to Cranelift. The frontend owns the type store during analysis and hands the frozen store and function bodies to code generation. `--emit-ir` records the Cranelift functions already compiled for the object file. The [experimental transform](../ir/src/transform.rs) separately borrows the syntax tree and type store and returns its own module. It has no native backend.

Keep the experimental IR independent of native compilation. New syntax first
needs typed-AST and native tests; do not duplicate its lowering in the
experimental module without an inspection use case. Unsupported inspection
nodes should return a span-bearing diagnostic. The CLI's `--emit-ir` continues
to dump Cranelift output, not the experimental representation.

## Verifying changes

Run `cargo test --workspace --no-fail-fast`. Each [portable fixture](../compiler-tests/src/lib.rs) is a separate test. Register new files in the passing list or add a failing case with a diagnostic substring. Passing cases must emit an object. The harness writes no snapshots and has no update mode. Target-specific calling conventions and symbol spellings stay out of the expectations.

The [driver tests](../cli/tests/driver.rs) run the same program with and without IR inspection, compare repeated dumps, and check shadowed bindings and bounds traps. The [ownership tests](../cli/tests/ownership.rs) use a C fixture to record destructor order. Linux native tests require GCC. Use `cargo test -p compiler-tests function_call` to filter the portable suite.

Run `cargo test -p cli --test diagnostics` for the source-span, output-path and
deterministic malformed-input checks. The corpus mutates short, valid sources at
UTF-8 character boundaries and checks that the CLI either analyses them or
reports an error without panicking; it never runs generated native programs.
Add a small named regression for each confirmed compiler crash rather than
depending on the corpus to rediscover it.

For a Linux allocator check, run the following with GCC and libasan installed. This links the allocator interceptors and checks leaks. Cranelift-generated instructions do not receive sanitizer instrumentation.

```sh
cargo run -p cli -- examples/array.rl --include=-fsanitize=address -o /tmp/real-array
ASAN_OPTIONS=detect_leaks=1 /tmp/real-array
```
