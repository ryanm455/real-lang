# Working with Real Lang

Use [the syntax guide](SYNTAX.md) for supported spellings. The
[agent-first roadmap](docs/AGENT_FIRST_ROADMAP.md) tracks ideas and evidence.
Start with a nearby executable example: [user-list greeting](examples/greet-users.rl),
[arrays](examples/array.rl), [recoverable errors](examples/result.rl),
or [generic collections](examples/collection.rl).

Start with [quiet frontend validation](docs/CHECK.md). From the repo root:

```sh
cargo run -q -p cli -- --check examples/greet-users.rl
```

Add `--format json` for machine-readable errors on stderr. Success is silent
in either format. Checking does not link or run the program.

For native verification, use Rust nightly and the host C toolchain:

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
Prefer a narrow native test that runs the changed behavior. Use
`--emit-mir` or `--analyze-only` only when you need an IR or AST dump.

Use copyable value semantics where possible. Preserve explicit mutation,
exhaustive matching and scope cleanup. Keep edits small and report the exact
checks run, plus anything unverified.
