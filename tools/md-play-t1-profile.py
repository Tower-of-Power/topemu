#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Profile native Sonic 2, fields [720,1020), with disjoint T1 block prices.

Retain P2 owning-symbol groups and split window symbols by line tables.
Charge inlined port work to kernel/port even inside an engine owner.
Build with line tables; private media stay in TOP_X32_CORPUS.
"""
import argparse
import bisect
import collections
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("x", Path(__file__).with_name("x32-profile.py"))
x = importlib.util.module_from_spec(spec)
spec.loader.exec_module(x)


def group(function, path):
    if path.startswith(("top-m68000/", "top-z80/")):
        if path.startswith("top-m68000/") and "PlayPort" in function and (
            "::access" in function or function.startswith("access<")
        ):
            return "kernel_port"
        return "engines"
    if path == "top-core/src/md/play/kernel.rs":
        return "kernel_port"
    if path == "top-core/src/md/play.rs":
        if "generic" in function or "closed_cycle" in function:
            return "generic_remainder"
        if "PlayPort" in function or function.startswith((
            "cycle_impl", "cycle<", "finish<", "lookahead_floor", "assert_delta", "count<"
        )):
            return "kernel_port"
        return "slice_loop"
    if path.startswith((
        "top-core/src/md/scheduler", "top-core/src/md/board", "top-core/src/md/effects"
    )):
        return "generic_remainder"
    return "devices_output_other"


def classify(owner, frames):
    if not frames:
        return "unattributed"
    path, function, _ = frames[0]
    if "play::kernel" in owner or (
        "PlayPort" in owner and not owner.startswith(("<top_z80", "top_z80"))
    ):
        return "kernel_port"
    if "top_z80" in owner or "top_m68000" in owner:
        # Inlining a port into an engine is not an engine saving.
        inner = group(function, path)
        return inner if inner == "kernel_port" else "engines"
    return group(function, path)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("binary", "scratch", "json"):
        parser.add_argument("--" + key, required=True)
    args = parser.parse_args()
    binary = str(Path(args.binary).resolve())
    directory = Path(args.scratch)
    directory.mkdir(exist_ok=True)
    os.environ["TOP_X32_REPORT"] = str(directory / "run.json")
    for key in (
        "TOP_X32_COUNTERS", "TOP_X32_VALIDATE", "TOP_X32_EXACT", "TOP_X32_PROFILE",
        "TOP_X32_NO_DIGEST", "TOP_X32_RESTORE", "TOP_MD_SEEDED"
    ):
        os.environ.pop(key, None)
    cpu, selection = x.choose_cpu(os.sched_getaffinity(0))
    x.md.Hold = x.NativeHold
    x.md.WORKLOADS = (*x.md.WORKLOADS, "sonic2")
    report = x.md.measure(binary, "sonic2", 300, cpu=cpu, sample=200003)
    if report["lost"] or report["throttled"]:
        raise x.md.ProfileError("lost or throttled samples")
    addresses = collections.Counter()
    for (ip, *_), count in report["samples"].items():
        address = None
        for low, high, offset in report["segments"]:
            if low <= ip < high:
                address = ip - low + offset + report["delta"]
                break
        addresses[address] += count
    frames = x.md.symbolize(binary, {v for v in addresses if v is not None})
    symbols = []
    command = ["llvm-nm", "--defined-only", "--numeric-sort", "--print-size", "--demangle", binary]
    for line in subprocess.check_output(command, text=True).splitlines():
        fields = line.split(None, 3)
        if len(fields) == 4:
            try:
                symbols.append((int(fields[0], 16), int(fields[1], 16), fields[3]))
            except ValueError:
                pass
    starts = [v[0] for v in symbols]

    def owner(address):
        if address is None:
            return ""
        index = bisect.bisect_right(starts, address) - 1
        if index >= 0 and address < symbols[index][0] + symbols[index][1]:
            return symbols[index][2]
        return ""

    groups = collections.Counter()
    lines = collections.Counter()
    functions = collections.Counter()
    owners = collections.Counter()
    raw = []
    for address, count in addresses.items():
        repo = [(path.split("/crates/", 1)[-1], fn, line)
                for path, fn, line in frames.get(address, []) if "/crates/" in path]
        name = owner(address)
        owners[name] += count
        bucket = classify(name, repo)
        if repo:
            path, function, line = repo[0]
            lines[(bucket, path, line)] += count
            functions[(bucket, function)] += count
        raw.append({"owner": name, "frames": repo, "samples": count})
        groups[bucket] += count
    total = sum(addresses.values())
    unit = report["instructions"] / 300 / total
    result = {
        "binary": x.identity(binary), "period": 200003, "fields": 300,
        "cpu": cpu, "selection": selection,
        "instructions_per_field": report["instructions"] / 300,
        "samples": total, "lost": report["lost"], "throttled": report["throttled"],
        "groups": {key: count * unit for key, count in groups.items()},
        "functions": [dict(group=g, function=f, samples=n, instructions_per_field=n * unit)
                      for (g, f), n in functions.most_common()],
        "lines": [dict(group=g, file=f, line=l, samples=n, instructions_per_field=n * unit)
                  for (g, f, l), n in lines.most_common()],
        "owners": [dict(symbol=name, samples=count, instructions_per_field=count * unit)
                   for name, count in owners.most_common()],
        "work": json.loads((directory / "run.json").read_text()),
        "grouping": "P2 owning-symbol groups plus repository line tables for window owners; "
                    "inlined kernel/port frames stay in kernel/port.",
    }
    # Scratch retains enough information to audit grouping without rerunning PMU.
    (directory / "sample-frames.json").write_text(json.dumps(raw) + "\n")
    Path(args.json).write_text(json.dumps(result, indent=2) + "\n")
    print(result["instructions_per_field"], result["groups"], flush=True)


if __name__ == "__main__":
    main()
