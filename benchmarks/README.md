# Repeatable native measurement

Use Linux, Python 3, GCC with GNU linker wrapping, and the repository's Rust nightly:

```sh
cargo build --release -p cli
python3 benchmarks/run.py --compiler target/release/cli --runs 7 > measurement.json
```

The fixed workload runs 200,000 rounds of range iteration, array snapshotting
and copy-on-write mutation. The harness verifies the exact integer checksum,
records compiler and fixture fingerprints, and reports each sample and its
median and range. It warms compilation and execution once each, then measures
the compiler and linker together and the native process separately. The timings
include process launch; they do not include building the Rust compiler binary.

A separate, untimed native run counts malloc and free calls from the linked
program, using linker wrapping. These are call counts for the fixture, not
peak memory or a claim about allocator calls inside shared libraries. The
driver test checks exact allocation/release counts for array snapshots,
early exits and integer ranges without any wall-clock threshold.

For a before/after comparison, build both commits with the same Rust toolchain,
run both on the same otherwise idle host with the same compiler optimisation,
and preserve the JSON outputs. Compare only matching fixture fingerprints
and native optimisation settings. Treat small timing differences inside the
observed ranges as inconclusive.
