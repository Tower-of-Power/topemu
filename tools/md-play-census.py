#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""P1 preflight on Sonic 2 [720,1020), using the native retained-field row.

Build x32-bench with x32-counted for --counter-binary, and with x32-bench
for --binary. Supply the decoded SHA-1-addressed file in TOP_X32_CORPUS.
Uses md-profile's checked, user-only PMU and x32-profile's READY/DONE driver.
Counter and validation runs are never used as clean performance measurements.
"""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import shlex
import sys

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("x32_profile", Path(__file__).with_name("x32-profile.py"))
profile = importlib.util.module_from_spec(spec)
spec.loader.exec_module(profile)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--counter-binary", required=True)
    parser.add_argument("--scratch", required=True)
    parser.add_argument("--json", required=True)
    parser.add_argument("--repeat", type=int, default=9)
    args = parser.parse_args()
    if args.repeat < 1:
        parser.error("--repeat must be positive")
    binary = str(Path(args.binary).resolve())
    counter_binary = str(Path(args.counter_binary).resolve())
    cpu, selection = profile.choose_cpu(os.sched_getaffinity(0))
    pair = profile.siblings(cpu)
    helpers = os.sched_getaffinity(0) - pair
    if helpers:
        os.sched_setaffinity(0, helpers)
    print(f"Selected CPU {cpu}, siblings {sorted(pair)}", flush=True)
    def pinned(path, name):
        wrapper = Path(args.scratch) / name
        wrapper.write_text(f'#!/bin/sh\nexec taskset -c {cpu} {shlex.quote(path)} "$@"\n')
        wrapper.chmod(0o700)
        return str(wrapper.resolve())
    ordinary_runner = pinned(binary, "ordinary-taskset")
    counted_runner = pinned(counter_binary, "counted-taskset")
    validation = profile.run(ordinary_runner, "sonic2", 300, cpu, args.scratch, validate=True, pmu=False)
    counted = profile.run(counted_runner, "sonic2", 300, cpu, args.scratch, counted=True, validate=True, pmu=False)
    keys = ("payload_sha1", "start", "end", "ticks", "pcm_frames", "pixels", "final_hash", "native_digests", "field_hashes", "pcm_sha1")
    for key in keys:
        if validation[key] != counted[key]:
            raise profile.md.ProfileError(f"census changed {key}")
    counts = counted["counts"]
    requests = sum(v for k, v in counts.items() if k.startswith("md.p1.request."))
    assert requests == counts["md.p1.cpu_requests"] + counts.get("md.p1.device_requests", 0)
    local = counts.get("md.p1.local_requests", 0) / requests
    closed = counts.get("md.p1.closed_entries", 0) / counts["md.p1.cpu_entries"]
    Path(args.scratch, "preflight.json").write_text(json.dumps(counted, indent=2) + "\n")
    print(f"Preflight: local {local:.4%}, closed entries {closed:.4%}", flush=True)
    runs = []
    for i in range(args.repeat):
        print(f"Clean PMU replay {i + 1}/{args.repeat}", flush=True)
        row = profile.run(ordinary_runner, "sonic2", 300, cpu, args.scratch)
        for key in keys[:8]:
            if row[key] != validation[key]:
                raise profile.md.ProfileError(f"clean replay changed {key}")
        runs.append(row)
    result = {"protocol": {"fields": [720, 1020], "counter": "PMU user instructions; no multiplexing", "cpu": cpu, "selection": selection},
              "host": {"platform": profile.platform.platform(), "cpu_model": next(line.split(":", 1)[1].strip() for line in Path("/proc/cpuinfo").read_text().splitlines() if line.startswith("model name"))},
              "binary": profile.identity(binary), "counter_binary": profile.identity(counter_binary),
              "ordinary": profile.summarize(runs), "runs": runs, "validation": validation,
              "census": counted, "local_request_fraction": local, "closed_entry_fraction": closed,
              "decision": "continue" if local >= .85 and closed >= .85 else "stop before loop"}
    Path(args.json).write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps({key: result[key] for key in ("ordinary", "local_request_fraction", "closed_entry_fraction", "decision")}, indent=2), flush=True)


if __name__ == "__main__":
    main()
