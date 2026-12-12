#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""F9d on Linux. Count the two real threads between the READY/DONE handshakes."""
import argparse
import contextlib
import csv
import fcntl
import importlib.util
import itertools
import os
import selectors
from pathlib import Path
import subprocess
import sys

spec = importlib.util.spec_from_file_location("md_profile", Path(__file__).with_name("md-profile.py"))
pmu = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pmu)


def response(selector, child, timeout):
    if not selector.select(timeout):
        raise pmu.ProfileError("timed out waiting for benchmark")
    return child.stdout.readline()


def run(args, workload, entry, placement):
    command = [args.binary, "frontend", workload, entry, placement, str(args.fields)]
    with contextlib.ExitStack() as stack:
        child = stack.enter_context(subprocess.Popen(command, text=True, stdin=subprocess.PIPE,
                                                     stdout=subprocess.PIPE))
        stack.callback(child.kill)
        selector = stack.enter_context(selectors.DefaultSelector())
        selector.register(child.stdout, selectors.EVENT_READ)
        pmu.parse_ready(response(selector, child, 60), child.pid)
        tasks = Path(f"/proc/{child.pid}/task")
        core, = [int(p.name) for p in tasks.iterdir() if (p / "comm").read_text().strip() == "top-core"]
        counters = []
        for tid, cpu in ((core, args.core_cpu), (child.pid, args.presenter_cpu)):
            os.sched_setaffinity(tid, {cpu})
            fd = pmu.perf_open(tid, pmu.INSTRUCTIONS)
            stack.callback(os.close, fd)
            counters.append(fd)
        for fd in counters:
            fcntl.ioctl(fd, pmu.ENABLE, 0)
        child.stdin.write("\n")
        child.stdin.flush()
        result = response(selector, child, 60 + args.fields).split()
        for fd in counters:
            fcntl.ioctl(fd, pmu.DISABLE, 0)
        if len(result) != 10 or result[0] != "DONE":
            raise pmu.ProfileError(f"unexpected benchmark result {result!r}")
        counts = [pmu.read_count(fd) for fd in counters]
        child.stdin.write("\n")
        child.stdin.flush()
        if child.wait(timeout=30) != 0:
            raise pmu.ProfileError("benchmark exited unsuccessfully")
        return [*counts, *result[1:]]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--core-cpu", required=True, type=int)
    parser.add_argument("--presenter-cpu", required=True, type=int)
    parser.add_argument("--repeat", type=int, default=3)
    parser.add_argument("--fields", type=int, default=180)
    parser.add_argument("workloads", nargs="+", choices=("full", "game", "game-h32"))
    args = parser.parse_args()
    if min(args.repeat, args.fields) < 1:
        parser.error("repeat and fields must be positive")
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow("run workload entry placement fields core_insns presenter_insns host_s emu_s "
                    "missed slips underruns shown dropped band final_picture_sample".split())
    pictures = {}
    for i in range(args.repeat):
        placements = ("core", "presenter") if i % 2 == 0 else ("presenter", "core")
        for workload, entry, placement in itertools.product(args.workloads, ("play", "armed"), placements):
            result = run(args, workload, entry, placement)
            if pictures.setdefault(workload, result[-1]) != result[-1]:
                raise pmu.ProfileError(f"{workload}: final picture samples disagree")
            writer.writerow([i + 1, workload, entry, placement, args.fields, *result])
            sys.stdout.flush()


if __name__ == "__main__":
    main()
