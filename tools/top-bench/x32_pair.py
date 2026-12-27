#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Pair two release x32-bench binaries on one Linux CPU (#3463).

Use the x32-bench feature alone. Default rows need no media. Add --corpus
with TOP_X32_CORPUS set for the original 720 + 200 field windows. --verify
replays each profile separately with state and A/V hashing outside the PMU run.
"""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import statistics
import tempfile

spec = importlib.util.spec_from_file_location(
    "x32_profile", Path(__file__).resolve().parents[1] / "x32-profile.py"
)
profile = importlib.util.module_from_spec(spec)
spec.loader.exec_module(profile)


def pair(args, row, warmup, fields, directory):
    os.environ["TOP_X32_WARMUP"] = str(warmup)
    os.environ["TOP_X32_PER_FIELD"] = "1"

    def replay(binary, *, validate=False, exact=False):
        return profile.run(str(binary.resolve()), row, fields, args.cpu, directory,
                           validate=validate, exact=exact, pmu=not validate)

    base, head = replay(args.base), replay(args.head)
    if base["profile"] != head["profile"]:
        raise ValueError(f"{row}: different 32X execution profiles")
    profile.equivalent(base, head)
    # The outer counter rejects multiplexing. It also includes the small
    # amount of work between fields. Keep the inner counts for the distribution
    # and expose the difference so any undercount is visible on each side.
    totals = [report["instructions"] for report in (base, head)]
    counts = []
    for report in (base, head):
        if len(report["per_field"]) != fields:
            raise ValueError(f"{row}: missing field counts")
        samples = [entry[0] for entry in report["per_field"]]
        if min(samples) <= 0:
            raise ValueError(f"{row}: empty instruction counter")
        counts.append(samples)
    for i, (left, right) in enumerate(zip(base["per_field"], head["per_field"])):
        if left[1:] != right[1:]:
            raise ValueError(f"{row}: different SH-2 retirements in field {i}")
    if args.verify:
        del os.environ["TOP_X32_PER_FIELD"]
        for exact in (False, True):
            left = replay(args.base, validate=True, exact=exact)
            right = replay(args.head, validate=True, exact=exact)
            profile.equivalent(left, right)
            if not exact and profile.work(left) != profile.work(base):
                raise ValueError(f"{row}: validation changed the measured guest work")
    delta = [b - a for a, b in zip(*counts)]
    print(json.dumps(dict(row=row, profile=base["profile"], warmup=warmup, fields=fields,
                          verified=args.verify, final_hash=base["final_hash"],
                          wall_ms=[r["wall"] * 1000 / fields for r in (base, head)],
                          mean=[n / fields for n in totals],
                          mean_delta=(totals[1] - totals[0]) / fields,
                          outside_fields=[n - sum(c) for n, c in zip(totals, counts)],
                          field_mean_delta=statistics.mean(delta),
                          median=[statistics.median(c) for c in counts],
                          p99=[sorted(c)[(99 * fields - 1) // 100] for c in counts],
                          maximum=[max(c) for c in counts],
                          worst_delta=max(delta), slower=sum(d > 0 for d in delta))),
          flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("base", type=Path)
    parser.add_argument("head", type=Path)
    parser.add_argument("--cpu", type=int, required=True)
    parser.add_argument("--corpus", action="store_true")
    parser.add_argument("--verify", action="store_true")
    args = parser.parse_args()
    affinity = os.sched_getaffinity(0)
    if args.cpu not in affinity:
        parser.error("choose an available CPU")
    helpers = affinity - profile.siblings(args.cpu)
    if helpers:
        os.sched_setaffinity(0, helpers)
    for key in ("TOP_X32_MOVIE", "TOP_X32_FAST_ROM", "TOP_X32_PAD6"):
        os.environ.pop(key, None)
    with tempfile.TemporaryDirectory() as directory:
        for row in ("quiet-mul", "quiet-alu", "quiet-exit"):
            pair(args, row, 4, 30, directory)
        pair(args, "synthetic", 60, 30, directory)
        if args.corpus:
            for row in ("after-burner", "virtua-racing"):
                pair(args, row, 720, 200, directory)


if __name__ == "__main__":
    main()
