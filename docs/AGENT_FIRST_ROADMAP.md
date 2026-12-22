# Agent-first Real Lang

Goal is a language which is agent-first, elegant and token-efficient.

Make a correct, tested edit cheap to produce and easy for a person to review.
Take readable control flow from Python, familiar typed expressions from
TypeScript, and Swift-style value semantics. Keep ownership
and mutation visible where they matter. A shorter spelling earns its place
when it helps complete a whole task, not just when it removes characters.

[Anthropic's Rattle](https://github.com/anthropics/rattle) is a precedent for
repo-native agent guidance and checkable feedback. Its Rust-like syntax and
proof system are not goals for Real.

## Initial features

[SYNTAX.md](../SYNTAX.md) documents the supported language; [AGENTS.md](../AGENTS.md)
points to runnable examples and available checks.

1. **Quiet frontend checks.** [`--check`](CHECK.md) succeeds silently;
   `--check --format json` reports machine-readable diagnostics on failure.
   Parse/import checks still stop at the first failure; better error recovery
   and reliable suggested edits remain follow-ups.
2. **Explicit, typed `try` for `Result`.** A local initializer such as
   `let value = try readValue();` evaluates its operand once and either
   yields the success payload or returns the error unchanged with normal
   cleanup. The enclosing function must have the same error type. Use
   exhaustive `match` to recover or change error types. A standalone `try`
   statement can discard a success value; bind to a local before using a
   success value inside a larger expression.
3. **Expression-bodied closures.** `items.map(fn(x) => x * 2)` is shorthand
   for `items.map(fn(x) { ret x * 2; })`. Both use the same contextual typing
   and capture rules; keep block bodies for multiple statements.

## Deferred

Consider named-field shorthand (`new User { name, age }`) only after measuring
its value. It is not supported yet. Keep `new` and named fields rather than
introducing positional constructors for this change.

Preserve `T?`, exhaustive matches, explicit ownership modes and existing
brace/semicolon conventions. The formatter, language server and unrelated
syntax rewrites are out of scope.

## What we have measured

- In the pre-feature baseline, `--analyze-only` emitted about 11,000 tokens of AST
  and standard-library output for the 22-line greeting example. This measures
  baseline tool output, not an agent run. A missing semicolon in a test source
  pointed at the next statement and listed 21 expected terminals.
- In equivalent source sketches, explicit `try` reduced a two-step pipeline
  function from **67 to 41 tokens**, and expression closures reduced a
  map/filter/reduce example from **67 to 61**. Both results held with tiktoken
  0.14.0's `o200k_base` and `cl100k_base`. The original examples compiled and
  ran; the shorter spellings were design sketches when measured. These are
  source counts, not Claude counts or evidence of fewer turns.

## Evaluation before calling it an improvement

Compare a pinned baseline with each candidate on the same held-out tasks:
fix an ordinary compiler diagnostic, implement a two-stage failure pipeline,
and edit a small collection transform. Give agents the same task text, model
version, effort, tools, time/token budget and public examples. Reset the
checkout and session for every run. Use the same independent native tests
for both versions, including early-return cleanup where applicable. Keep the
tests and reference solutions out of the starting context. Repeat runs per
task and retain per-run outcomes, not just an aggregate.

Record tests passed, first-attempt success, repair rounds, compiler-output
size, and input/output tokens including tool messages where usage is visible.
Label unavailable usage rather than estimating total model cost from source.
Compare token use for successful runs and report the failure rate alongside
it. Inspect the final diffs for readability. Prefer an improvement that
maintains correctness and reduces tested-edit cost over one that simply
wins a source-token count.
