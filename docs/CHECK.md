# Quiet frontend validation

Run `real-lang --check main.rl` or `real-lang --check --manifest-path real.json`
to parse, resolve imports, type-check and check ownership without generating a
native program or writing a package lock. Add `--locked` for a manifest check
that requires an up-to-date lock without changing it. Build the program
normally to check backend and linker errors.

Success is silent (exit 0). On a check failure (exit 1), the default is a
human-readable diagnostic on stderr. With `--check --format json`, stderr
instead contains one JSON object and stdout remains empty. Option/usage errors
(exit 2) are CLI errors, not JSON check diagnostics.

```json
{
  "version": 1,
  "diagnostics": [
    {
      "code": "semantic",
      "path": "/project/main.rl",
      "range": {"start": 20, "end": 27},
      "message": "Undeclared variable: missing",
      "notes": []
    }
  ]
}
```

Codes identify a stable category: `syntax`, `source`, `import`, `semantic`
or `package`; do not match on message text. A range contains zero-based
UTF-8 byte offsets with an exclusive end, or is `null` for package graph
errors that lack a source span. Notes provide a related path, range and
message. Source checks still stop at the first parse/import failure; semantic
checks may report more than one diagnostic. The suggested syntax alternatives
are possibilities, not guaranteed repairs. The existing `--parse-only` and
`--analyze-only` modes retain their debug output.
