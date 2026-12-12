#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Run the join-bench cells in shuffled order without changing CPU state."""

import argparse
import csv
import random
import subprocess
import sys
from pathlib import Path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--same", type=int, nargs=2, required=True, metavar=("A", "B"))
    parser.add_argument("--cross", type=int, nargs=2, required=True, metavar=("A", "B"))
    parser.add_argument(
        "--smt", type=int, nargs=2, metavar=("A", "B"),
        help="select the all-CPUs-online review matrix with this SMT sibling pair",
    )
    parser.add_argument("--seed", type=int, default=0)
    args = parser.parse_args()

    original_work = [(0, 0), (1000, 1000), (5000, 5000), (1000, 5000), (5000, 1000)]
    placements = [("same", args.same), ("cross", args.cross)]
    cells = []
    repetitions = 15
    if args.smt:
        repetitions = 11
        review_work = [(0, 0), (5000, 5000), (7000, 7000), (2000, 8000), (8000, 2000)]
        for label, cpus in placements:
            workloads = review_work
            if label == "same":
                workloads = workloads + [(1000, 5000), (5000, 1000)]
            for work in workloads:
                cells.extend((label, cpus, work, mode, "batch") for mode in ("spin", "control"))
        for mode in ("spin", "control"):
            cells.append(("smt", args.smt, (5000, 5000), mode, "batch"))
        serial_work = sorted({work for _, _, work, _, _ in cells if work != (0, 0)})
    else:
        for label, cpus in placements:
            for work in original_work:
                cells.append((label, cpus, work, "control", "batch"))
                for mode in ("spin", "futex", "ring"):
                    cells.extend((label, cpus, work, mode, timing) for timing in ("batch", "sample"))
        serial_work = original_work

    cells.extend(("serial", args.same, work, "serial", "batch") for work in serial_work)
    binary = args.binary.resolve(strict=True)
    rng = random.Random(args.seed)
    output = csv.writer(sys.stdout, lineterminator="\n")
    output.writerow(
        ("repeat", "placement", "cpu_a", "cpu_b", "insns_a", "insns_b", "mode", "timing", "values")
    )
    for repeat in range(1, repetitions + 1):
        rng.shuffle(cells)
        for label, cpus, work, mode, timing in cells:
            command = [
                str(binary), mode, *map(str, cpus), *map(str, work),
                "20000", "300000", timing,
            ]
            values = subprocess.check_output(command, text=True).strip()
            output.writerow((repeat, label, *cpus, *work, mode, timing, values))
        sys.stdout.flush()


if __name__ == "__main__":
    main()
