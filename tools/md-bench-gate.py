#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Gate md-bench user-mode instructions on Linux. Pin to one CPU with taskset."""
import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path

_SPEC = importlib.util.spec_from_file_location(
    "md_profile", Path(__file__).with_name("md-profile.py")
)
md_profile = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(md_profile)

WORKLOADS = ("full", "ordinary", "both", "game", "game-nosram", "full-sinks", "game-sinks")
RESOLVER_BUDGETS = {"h40-resolver": 3_000_000, "h32-resolver": 1_850_000}
FRONTEND_WORKLOADS = ("full-session", "game-session", *RESOLVER_BUDGETS)
CARTRIDGES = ("full-machine.bin", "ordinary.bin", "game.bin", "game-h32.bin", "game-nosram/game.bin")


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def measure(binary, cpu):
    medians = {}
    for name in (*WORKLOADS, *FRONTEND_WORKLOADS):
        report = md_profile.gate_count(binary, name, cpu=cpu)
        counts, median = report["runs"], report["median"]
        spread = (max(counts) - min(counts)) / median
        units = "emulated s"
        divisor = report["seconds"]
        if name in RESOLVER_BUDGETS:
            units = "field"
            divisor *= md_profile.FIELDS_PER_SECOND
        print(f"{name:12} {median / divisor:15,.2f} instructions/{units}"
              f"  (median {median:,} instructions, sample spread {spread:.6%})", flush=True)
        medians[name] = median
    return medians


def gate(take_medians, references, seconds):
    def compare():
        measured = take_medians()
        excess = set()
        for name in WORKLOADS:
            count, reference = measured[name], references[name]
            over = count * 100 > reference * 101
            if over:
                excess.add(name)
            print(f"{name:12} {count / seconds:15,.2f} vs {reference / seconds:15,.2f}"
                  f" instructions/emulated s  {count / reference - 1:+.4%}"
                  f"  {'OVER' if over else 'PASS'}", flush=True)
        for name, sink in (("full-session", "full-sinks"), ("game-session", "game-sinks")):
            count, reference = measured[name], measured[sink]
            over = count * 100 > reference * 102
            if over:
                excess.add(name)
            print(f"{name:12} {count / reference - 1:+.4%} over {sink} (limit +2%)"
                  f"  {'OVER' if over else 'PASS'}", flush=True)
        fields = seconds * md_profile.FIELDS_PER_SECOND
        for name, budget in RESOLVER_BUDGETS.items():
            count = measured[name]
            over = count > fields * budget
            if over:
                excess.add(name)
            print(f"{name} {count / fields:,.0f} vs {budget:,} instructions/field"
                  f"  {'OVER' if over else 'PASS'}", flush=True)
        return excess

    failed = compare()
    if failed:
        print("Repeating the gate once after an over-tolerance result.", flush=True)
        failed &= compare()
    if failed:
        print("FAIL: repeated excess in " + ", ".join(sorted(failed)))
    else:
        print("PASS: no workload exceeded its limit twice.")
    return not failed


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/release/md-bench"))
    parser.add_argument("--baseline", type=Path,
                        default=Path(__file__).with_name("md-bench-baseline.json"),
                        help="use the base revision's file when a PR updates the baseline")
    args = parser.parse_args()
    affinity = os.sched_getaffinity(0)
    if len(affinity) != 1:
        parser.error("pin the runner to one CPU with taskset -c CPU")

    try:
        baseline = json.loads(args.baseline.read_text())
        samples, seconds = md_profile.GATE_RUNS, md_profile.GATE_SECONDS
        protocol = {
            "samples": samples,
            "emulated_seconds": seconds,
            "warmup_emulated_seconds": md_profile.WARMUP_SECONDS,
        }
        for field, expected in protocol.items():
            value = baseline[field]
            if type(value) is not int or value != expected:
                raise ValueError(f"baseline {field} must be {expected} for the 4c-0 protocol")
        references = baseline["median_instructions"]
        if any(type(references[name]) is not int or references[name] <= 0 for name in WORKLOADS):
            raise ValueError("baseline instruction medians must be positive integers")
        rom_dir = Path(os.environ["TOP_MD_TESTROM_DIR"])
        for name in CARTRIDGES:
            if sha256(rom_dir / name) != baseline["cartridge_sha256"][name]:
                raise ValueError(f"{name} does not match the baseline cartridge hash")
        binary = args.binary.resolve(strict=True)
        cpu, = affinity
        print(f"CPU {cpu}, {samples} samples of {seconds} emulated seconds per workload")
        print(f"md-bench SHA-256 {sha256(binary)}")
        print(f"Baseline {args.baseline} (original rows: {baseline['commit']})", flush=True)
        for name, pin in baseline["workload_pins"].items():
            print(f"  {name}: {pin['commit']} (md-bench SHA-256 {pin['binary_sha256']})",
                  flush=True)
        return 0 if gate(lambda: measure(binary, cpu), references, seconds) else 1
    except (OSError, KeyError, TypeError, ValueError, RuntimeError) as error:
        parser.exit(2, f"{parser.prog}: {error}\n")


if __name__ == "__main__":
    raise SystemExit(main())
