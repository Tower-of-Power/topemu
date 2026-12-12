#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Run the seven SH7604 workloads on Linux. Pin to one CPU with taskset.

In ns mode, set SH2_BENCH_RUN_STEPS to a divisor of 400,000 to measure
shorter run budgets with the same total steps per sample.
"""
import argparse
import ctypes
import fcntl
from fractions import Fraction
import json
import os
from pathlib import Path
import platform
import statistics
import struct
import subprocess


def instruction_counter(tid):
    # perf_event_attr v0: hardware instructions, disabled, user-space only.
    attr = struct.pack("=IIQQQQQ16x", 0, 64, 1, 0, 0, 0, 1 | 32 | 64)
    syscall = {"x86_64": 298, "aarch64": 241}[platform.machine()]
    libc = ctypes.CDLL(None, use_errno=True)
    fd = libc.syscall(syscall, attr, tid, -1, -1, 0)
    if fd < 0:
        raise OSError(ctypes.get_errno(), "perf_event_open")
    return fd


def sibling_busy_ticks():
    affinity = os.sched_getaffinity(0)
    cpu, = affinity
    topology = Path(f"/sys/devices/system/cpu/cpu{cpu}/topology/thread_siblings")
    siblings = int(topology.read_text().replace(",", ""), 16) & ~(1 << cpu)
    total = 0
    for line in Path("/proc/stat").read_text().splitlines():
        label, *fields = line.split()
        if label.startswith("cpu") and label[3:].isdigit() and siblings & (1 << int(label[3:])):
            total += sum(int(fields[i]) for i in (0, 1, 2, 5, 6, 7))
    return total


SAMPLE_STEPS = 400_000
WORKLOADS = ("alu", "branch", "load", "store", "store-hit", "cache-off", "short-drain")


def benchmark(binary, name, *, timing, run_steps=SAMPLE_STEPS):
    command = [binary, "bench_workload", "--exact", "--ignored", "--nocapture"]
    env = dict(os.environ, SH2_WORKLOAD=name, SH2_BENCH_RUN_STEPS=str(run_steps))
    with subprocess.Popen(command, env=env, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, text=True) as child:
        try:
            for line in child.stdout:
                if "READY " in line:
                    break
            else:
                raise RuntimeError("workload did not start")
            fd = instruction_counter(int(line.split("READY ")[1]))
            samples, times = [], []
            try:
                for _ in range(300):
                    busy = sibling_busy_ticks() if timing else None
                    fcntl.ioctl(fd, 0x2403, 0)  # PERF_EVENT_IOC_RESET
                    fcntl.ioctl(fd, 0x2400, 0)  # ENABLE
                    child.stdin.write("\n")
                    child.stdin.flush()
                    tag, guest, ns = child.stdout.readline().split()
                    fcntl.ioctl(fd, 0x2401, 0)  # DISABLE
                    host, = struct.unpack("=Q", os.read(fd, 8))
                    assert tag == "SAMPLE" and host > 0 and int(guest) > 0
                    if timing and sibling_busy_ticks() != busy:
                        continue
                    samples.append((host, int(guest)))
                    if timing:
                        times.append(int(ns) / int(guest))
                        print(name, "host", host, "guest", guest, "ns", ns)
                    if len(samples) == 9:
                        break
                else:
                    raise RuntimeError("could not collect nine sibling-idle samples")
                child.stdin.close()
            finally:
                os.close(fd)
            if child.wait() != 0:
                raise RuntimeError("workload failed")
            if timing:
                print(name, "median host/guest", round(float(median_rate(samples)), 2),
                      "ns/guest", round(statistics.median(times), 2), flush=True)
            return samples
        finally:
            child.kill()


def median_rate(samples):
    return statistics.median(Fraction(host, guest) for host, guest in samples)


def count_gate(binary, baseline):
    rates = {name: median_rate(benchmark(binary, name, timing=False)) for name in WORKLOADS}
    entry = baseline["entry_exit"]
    steps = entry["run_steps"]
    calls = SAMPLE_STEPS // steps
    short = benchmark(binary, "alu", timing=False, run_steps=steps)
    rates["entry/exit"] = statistics.median(
        (host - rates["alu"] * guest) / calls for host, guest in short
    )
    references = {**baseline["host_per_guest"], "entry/exit": entry["host_per_call"]}
    failed = set()
    print("workload       measured   baseline    change")
    for name, measured in rates.items():
        reference = references[name]
        over = measured * 100 > reference * 101
        if over:
            failed.add(name)
        print(f"{name:12} {float(measured):10.2f} {float(reference):10.2f} "
              f"{float(measured / reference - 1):+8.2%}  {'FAIL' if over else 'PASS'}")
    return failed


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mode", choices=("ns", "count"), default="ns",
                        help="report sibling-idle timings (default) or gate instruction counts")
    parser.add_argument("--baseline", type=Path,
                        default=Path(__file__).with_name("sh2-bench-baseline.json"),
                        help="count baseline (use the base revision's file for a re-baseline PR)")
    args = parser.parse_args()
    if len(os.sched_getaffinity(0)) != 1:
        parser.error("pin the runner to one CPU with taskset -c CPU")
    build = subprocess.check_output(["cargo", "test", "--release", "-p", "top-sh7604",
                                     "--test", "fold", "--no-run", "--message-format=json"],
                                    text=True)
    binary, = [item["executable"] for item in map(json.loads, build.splitlines())
               if item.get("executable")]
    if args.mode == "count":
        baseline = json.loads(args.baseline.read_text(), parse_float=Fraction)
        failed = count_gate(binary, baseline)
        if failed:
            print("Repeating the gate once after an over-tolerance result.")
            raise SystemExit(1 if failed & count_gate(binary, baseline) else 0)
    else:
        run_steps = int(os.environ.get("SH2_BENCH_RUN_STEPS", SAMPLE_STEPS))
        for workload in WORKLOADS:
            benchmark(binary, workload, timing=True, run_steps=run_steps)
