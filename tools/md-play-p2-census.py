#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Reprice P2 on the merged P1b loop, Sonic 2 fields [720,1020).

Pass a native-bench binary and a separate x32-counted binary. The counter
run must reproduce every field identity of the ordinary validation run.
Only the last, uninstrumented replay supplies the PMU measurement.
"""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("profile", Path(__file__).with_name("x32-profile.py"))
profile = importlib.util.module_from_spec(spec)
spec.loader.exec_module(profile)


def compact(row):
    import hashlib
    row = dict(row)
    for key in ("field_hashes", "seeded_cuts"):
        values = row.pop(key, [])
        row[key] = {"count": len(values), "sha256": hashlib.sha256(json.dumps(values).encode()).hexdigest()}
    return row


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--counter-binary", required=True)
    parser.add_argument("--scratch", required=True)
    parser.add_argument("--json", required=True)
    args = parser.parse_args()
    cpu, selection = profile.choose_cpu(os.sched_getaffinity(0))
    ready = profile.md.Hold.ready

    def pin(hold):
        pid = ready(hold)
        subprocess.run(["taskset", "-pc", str(cpu), str(pid)], check=True, stdout=subprocess.DEVNULL)
        return pid

    profile.md.Hold.ready = pin
    ordinary = profile.run(str(Path(args.binary).resolve()), "sonic2", 300, cpu, args.scratch, validate=True, pmu=False)
    counted = profile.run(str(Path(args.counter_binary).resolve()), "sonic2", 300, cpu, args.scratch, counted=True, validate=True, pmu=False)
    for key in ("field_hashes", "native_digests", "pcm_sha1", "ticks", "pcm_frames", "final_hash"):
        if ordinary[key] != counted[key]:
            raise profile.md.ProfileError(f"census changed {key}")
    measured = profile.run(str(Path(args.binary).resolve()), "sonic2", 300, cpu, args.scratch)
    assert measured["final_hash"] == ordinary["final_hash"]
    result = {"protocol": {"fields": [720, 1020], "cpu": cpu, "selection": selection,
                           "pmu": "user instructions, no multiplexing; validation and counters excluded"},
              "base": subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip(),
              "binary": profile.identity(args.binary), "counter_binary": profile.identity(args.counter_binary),
              "ordinary": compact(ordinary), "census": compact(counted), "pmu": compact(measured),
              "instructions_per_field": measured["instructions"] / 300,
              "counts_per_field": {key: value / 300 for key, value in counted["counts"].items()}}
    Path(args.json).write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps({"instructions_per_field": result["instructions_per_field"],
                      "counts_per_field": {k: v for k, v in result["counts_per_field"].items()
                                           if k.startswith(("md.play", "md.p2"))}}, indent=2), flush=True)


if __name__ == "__main__":
    main()
