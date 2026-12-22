# Local packages and locked builds

A Real package has one entry target and a versioned JSON manifest. Put the main
manifest at the package root; other manifests are discovered only through explicit
local dependency paths. For example, `real.json` can contain:

```json
{
  "format": 1,
  "name": "app",
  "version": "1.0.0",
  "entry": "src/main.rl",
  "dependencies": [
    { "name": "math", "version": "1.2.0", "path": "vendor/math" }
  ]
}
```

`entry` is a relative `.rl` file within the package; the containing directory
is its source root. A dependency path points to a directory with its own
`real.json` and an entry consisting of importable declarations. Resolved
dependency directories must stay inside the build project's root, even through
symlinks. A dependency can name a sibling directory, provided both are inside
the root. Package names are Real identifiers. Dependencies require exact
`MAJOR.MINOR.PATCH` versions and names matching their manifests. This format
supports local sources only: no registry, version ranges or build scripts.

In `src/main.rl`, `import {sum} from math;` imports from the dependency entry;
`import {twice} from math::ops;` loads `ops.rl` under the dependency’s source
root. Only direct dependencies are names in an importing package; a dependency
may itself use its own dependencies. Unprefixed imports use the current
package's own source root. An import cannot cross into a different package
through an ordinary local path.

From a compiler checkout, create the lock with a successful build:

```sh
cargo run -q -p cli -- --manifest-path /path/to/project/real.json -o /tmp/program
```

Commit the generated `real.lock` with the manifest and local package sources.
The lock records the sorted package graph, exact versions and project-relative
manifest and entry paths. Build without rewriting it:

```sh
cargo run -q -p cli -- --manifest-path /path/to/project/real.json --locked -o /tmp/program
```

A locked build rejects a missing or inconsistent lock. It does not fetch
sources, pin a Rust toolchain, or fingerprint source file contents. For an
identical native binary, use the same lock, input files, compiler, flags and
native toolchain. Passing a plain `.rl` entry file remains supported without
requiring a manifest or creating a lock.
