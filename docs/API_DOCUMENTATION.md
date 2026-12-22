# Generate API documentation

Use `--emit-docs` to type-check a source entry and generate its public API as
Markdown, without native code generation or linking. Substitute your source
entry point or package manifest in the examples below:

```sh
cargo run -p cli -- path/to/main.rl --emit-docs
cargo run -p cli -- path/to/main.rl --emit-docs -o API.md
cargo run -p cli -- --manifest-path real.json --locked --emit-docs -o API.md
```

Without `-o`, Markdown is written to standard output. The command uses the
same import resolver as a build. It documents the entry and the modules reached
through imports; unreferenced files are not scanned. For a manifest, only
declarations owned by the root package are listed, even when imported
dependencies participate in type checking. `--locked` checks the existing
resolution as usual. Documentation never creates or updates a package lock.

The output lists public declarations in each documented module, using their
source names rather than compiler symbols. Signatures include parameter modes,
return and callable types, generic constraints and public associated aliases; public
protocol requirements and enum cases are shown. Record fields and public
methods are listed without initializers or bodies. Private declarations,
embedded standard-library definitions and compiler intrinsics are omitted.
Modules and declarations are ordered by name, and fields, cases and members
retain declaration order. Absolute paths and timings are excluded.
