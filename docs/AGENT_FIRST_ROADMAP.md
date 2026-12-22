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

## Delivery order

The items below describe the intended design, not a list of shipped features.
[SYNTAX.md](../SYNTAX.md) documents the supported language; [AGENTS.md](../AGENTS.md)
points to runnable examples and available checks.

1. **Quiet checking and actionable diagnostics.** Add a frontend-only
   `--check` that succeeds silently, and a JSON mode for tools. Diagnostics
   should have stable codes, a path, a precise range and a short message. Offer
   a suggested edit only when it is reliable. Recover at safe boundaries
   where possible without inventing follow-on errors. Do not require native
   linking or write a package lock. Keep AST and MIR dumps opt-in.
2. **Explicit, typed `try` for `Result`.** In a `Result`-returning function,
   `let value = try readValue();` evaluates the operand once, takes the success
   payload or returns the error unchanged. The enclosing function must have
   the same error type. Preserve ordinary scope cleanup and moves on both
   paths. No hidden conversion, exception or new runtime mechanism. Use
   exhaustive `match` to recover or change the error type.
3. **Expression-bodied closures.** Allow `items.map(fn(x) => x * 2)` alongside
   the existing `items.map(fn(x) { ret x * 2; })`. Keep the `fn` cue, contextual
   typing and capture rules. Keep block bodies for multiple statements.
4. **Later candidate: named field shorthand.** Consider `new User { name, age }`
   for fields whose names match local bindings, after measuring its value.
   Keep `new` and named fields; no separate positional constructor syntax is
   needed for this change.

Preserve `T?`, exhaustive matches, explicit ownership modes and existing
brace/semicolon conventions. The formatter and language server are out of
scope. Land and test each step independently; avoid unrelated syntax rewrites.

## What we have measured

- The existing `--analyze-only` emitted about 11,000 tokens of AST
  and standard-library output for the 22-line greeting example. This measures
  current tool output, not an agent run. A missing semicolon in a test source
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
