"""Run one fixed native workload. Requires an existing compiler and Linux/GCC."""

import argparse
import hashlib
import json
from pathlib import Path
import platform
import statistics
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
FIXTURE = ROOT / "benchmarks" / "iteration.rl"
CHECKSUM = b"100001500000\n"


def timed(argv, timeout=120):
    started = time.perf_counter_ns()
    result = subprocess.run(argv, capture_output=True, timeout=timeout)
    elapsed = time.perf_counter_ns() - started
    if result.returncode:
        raise RuntimeError(f"{argv}: {result.stderr.decode(errors='replace')}")
    return elapsed, result.stdout


def summary(samples):
    return {
        "median_ms": statistics.median(samples) / 1_000_000,
        "min_ms": min(samples) / 1_000_000,
        "max_ms": max(samples) / 1_000_000,
        "samples_ms": [sample / 1_000_000 for sample in samples],
    }


def measure(compiler, runs, optimise, work):
    source = work / "workload.rl"
    source.write_bytes(FIXTURE.read_bytes())
    program = work / "workload"
    command = [compiler, f"--opt-level={optimise}", source, "-o", program]
    timed(command)  # warm compiler, fixture and linker caches
    compilation = [timed(command)[0] for _ in range(runs)]

    def run_native():
        elapsed, result = timed([program])
        if result != CHECKSUM:
            raise RuntimeError(f"Unexpected native checksum: {result!r}")
        return elapsed

    run_native()  # do not count the first native run
    runtime = [run_native() for _ in range(runs)]

    # Keep allocator instrumentation out of the runtime timing.
    source.write_bytes(
        FIXTURE.read_bytes()
        + b"\nextern fn reportAllocationCounts();\nreportAllocationCounts();\n"
    )
    timed(command + [
        "--include=-Wl,--wrap=malloc,--wrap=free",
        "-I",
        ROOT / "benchmarks/allocations.c",
    ])
    _, result = timed([program])
    checksum, counts = result.splitlines()
    if checksum + b"\n" != CHECKSUM:
        raise RuntimeError(f"Unexpected instrumented checksum: {checksum!r}")
    allocations, releases = map(int, counts.split())

    return {
        "compile_with_link_ms": summary(compilation),
        "native_process_ms": summary(runtime),
        "malloc_calls": allocations,
        "free_calls": releases,
        "net_allocations": allocations - releases,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--compiler", required=True, type=Path, help="path to a built cli binary")
    parser.add_argument("--runs", type=int, default=7)
    parser.add_argument("--optimise", choices=["none", "speed", "speed_and_size"], default="speed")
    args = parser.parse_args()
    if platform.system() != "Linux":
        parser.error("the allocation probe uses GNU linker wrapping on Linux")
    if args.runs < 1:
        parser.error("--runs must be at least 1")
    compiler = args.compiler.resolve()
    with tempfile.TemporaryDirectory(prefix="real-bench-") as tmp:
        metrics = measure(compiler, args.runs, args.optimise, Path(tmp))
    _, gcc = timed(["gcc", "--version"])
    print(json.dumps({
        "host": platform.platform(),
        "gcc": gcc.decode().splitlines()[0],
        "compiler_sha256": hashlib.sha256(compiler.read_bytes()).hexdigest(),
        "fixture_sha256": hashlib.sha256(FIXTURE.read_bytes()).hexdigest(),
        "native_optimisation": args.optimise,
        "warmups": 1,
        "measured_runs": args.runs,
        "checksum": int(CHECKSUM),
        **metrics,
    }, indent=2))


if __name__ == "__main__":
    main()
