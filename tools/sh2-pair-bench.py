#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Measure retired host instructions per external cycle or guest instruction in the SH-2 pair."""
import argparse
import fcntl
from fractions import Fraction
import importlib.util
import json
import os
from pathlib import Path
import statistics
import struct
import subprocess

_SPEC = importlib.util.spec_from_file_location(
    "sh2_bench", Path(__file__).with_name("sh2-bench.py")
)
sh2_bench = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(sh2_bench)

WORKLOADS = ("both-uncached", "uncached-asleep", "uncached-cached", "both-cached", "cached-asleep")
PROFILES = ("unwired", "wired")
TEST = "x32::pair::tests::bench_pair_external_cycles"


def marker(stream, tag):
    for line in stream:
        _, marker, value = line.partition(tag + " ")
        if marker:
            return int(value.split()[0])
    raise RuntimeError(f"missing {tag} from pair benchmark")


def sample(command, env, state):
    env = dict(env, TOP_PAIR_MEASURE="1")
    with subprocess.Popen(command, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          text=True) as child:
        try:
            fd = sh2_bench.instruction_counter(marker(child.stdout, "READY"))
            try:
                busy = sh2_bench.sibling_busy_ticks()
                fcntl.ioctl(fd, 0x2400, 0)  # PERF_EVENT_IOC_ENABLE
                child.stdin.write("\n")
                child.stdin.flush()
                ns = marker(child.stdout, "DONE")
                fcntl.ioctl(fd, 0x2401, 0)  # PERF_EVENT_IOC_DISABLE
                count, = struct.unpack("=Q", os.read(fd, 8))
                quiet = sh2_bench.sibling_busy_ticks() == busy
            finally:
                os.close(fd)
            child.stdin.write("\n")
            child.stdin.flush()
            if marker(child.stdout, "STATE") != state or child.wait() != 0:
                raise RuntimeError("pair workload state differs from the counted reference")
            return count, ns, quiet
        finally:
            if child.poll() is None:
                child.kill()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--samples", type=int, default=9)
    parser.add_argument("--baseline", type=Path,
                        default=Path(__file__).with_name("sh2-pair-bench-baseline.json"),
                        help="use the target branch baseline when proposing new medians")
    args = parser.parse_args()
    samples = args.samples
    if samples < 1:
        parser.error("--samples must be positive")
    cpus = os.sched_getaffinity(0)
    if len(cpus) != 1:
        raise SystemExit("Pin the benchmark to one CPU with taskset -c CPU.")
    messages = subprocess.check_output(
        ["cargo", "test", "--locked", "--release", "-p", "top-core", "--lib",
         "--no-run", "--message-format=json"], text=True
    )
    binary, = [item["executable"] for item in map(json.loads, messages.splitlines())
               if item.get("executable")]
    command = [binary, TEST, "--exact", "--ignored", "--nocapture"]
    baseline = json.loads(args.baseline.read_text(), parse_float=Fraction)
    failed = repeated_excess(command, baseline, samples)
    if failed:
        raise SystemExit("FAIL: repeated excess in " + ", ".join(sorted(failed)))
    print("PASS: no pair row exceeded +1% twice.")


def repeated_excess(command, baseline, samples):
    failed = count_gate(command, baseline, samples)
    if failed:
        print("Repeating the gate once after an over-tolerance result.", flush=True)
        failed &= count_gate(command, baseline, samples)
    return failed


def count_gate(command, baseline, samples):
    failed = set()
    for profile in PROFILES:
        print(f"SCI {profile}", flush=True)
        for name in WORKLOADS:
            row = baseline["workloads"][name]
            cost = measure(command, name, row, samples, profile)
            reference = row["cost"][profile]
            over = cost * 100 > reference * 101
            print(f"  baseline {float(reference):.2f}, change {float(cost / reference - 1):+.2%}"
                  f"  {'OVER' if over else 'PASS'}", flush=True)
            if over:
                failed.add(f"{profile}/{name}")
    return failed


def measure(command, name, row, samples, profile):
    env = dict(os.environ, TOP_PAIR_ROW=name, TOP_PAIR_PROFILE=profile)
    env.pop("TOP_PAIR_MEASURE", None)
    with subprocess.Popen(command, env=env, stdout=subprocess.PIPE, text=True) as oracle:
        cycles = marker(oracle.stdout, "CYCLES")
        retired = marker(oracle.stdout, "RETIRED")
        state = marker(oracle.stdout, "STATE")
        if oracle.wait() != 0:
            raise RuntimeError(f"{name}: counted reference failed")
    if (cycles, retired) != (row["grants"], row["retired"]):
        raise RuntimeError(f"{name}: workload differs from the baseline "
                           f"({cycles} grants, {retired} guest instructions)")
    units = cycles if row["unit"] == "external cycle" else retired
    if units <= 0 or (row["unit"] == "guest instruction" and cycles != 0):
        raise RuntimeError(f"{name}: unexpected work ({cycles} grants, {retired} retired)")
    print(f"{name}: {cycles} grants, {retired} guest instructions, state {state}", flush=True)
    counts, idle_ns = [], []
    for _ in range(samples):
        count, nanoseconds, quiet = sample(command, env, state)
        if count <= 0:
            raise RuntimeError(f"{name}: empty host instruction count")
        counts.append(count)
        if quiet:
            idle_ns.append(nanoseconds)
    cost = statistics.median(Fraction(count, units) for count in counts)
    print(f"{name}: {float(cost):.2f} host instructions/{row['unit']} "
          f"(range {min(counts)/units:.2f}..{max(counts)/units:.2f})",
          flush=True)
    if len(idle_ns) >= 3:
        print(f"  {statistics.median(idle_ns) / units:.2f} ns/{row['unit']} "
              f"from {len(idle_ns)} sibling-idle samples")
    return cost


if __name__ == "__main__":
    main()
