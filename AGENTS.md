# Working with Real Lang

Use [the syntax guide](SYNTAX.md) for what this checkout supports, not the
[agent-first roadmap](docs/AGENT_FIRST_ROADMAP.md) for proposed spellings.
Start with a nearby executable example: [user-list greeting](examples/greet-users.rl),
[arrays](examples/array.rl), [recoverable errors](examples/result.rl),
or [generic collections](examples/collection.rl).

Build with Rust nightly and the host C toolchain. Run from the repo root:

```sh
cargo run -q -p cli -- examples/greet-users.rl -o /tmp/real-greet-users
/tmp/real-greet-users
cargo test --workspace --no-fail-fast
```

Use [`--emit-docs`](docs/API_DOCUMENTATION.md) on the relevant entry or manifest
to inspect public signatures:

```sh
cargo run -q -p cli -- path/to/main.rl --emit-docs
```

The output omits private declarations and the embedded standard library;
consult [std](std/) when you need those interfaces.
Prefer a narrow native test that runs the changed behavior. Request
`--emit-mir` only to inspect control-flow IR; `--analyze-only` currently emits
a full AST, not quiet diagnostics.

Use copyable value semantics where possible. Preserve explicit mutation,
exhaustive matching and scope cleanup. Keep edits small and report the exact
checks run, plus anything unverified.
