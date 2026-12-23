#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Record the Mega Drive tower baseline of ADR-0041 (md-tower-baseline.json).

How to re-record:

1. Build the three shipping binaries at one commit. The commands are
   `build_command` in the baseline file:
     cargo build --locked --release -p top-app --bin topemu
     cargo build --locked --release -p md-bench
     cargo build --locked --release -p top-bench --features x32-bench --bin x32-bench
2. Prepare the inputs. None of them belongs in the repository.
     TOP_MD_TESTROM_DIR   md-bench cartridges built by testroms/Makefile. They
                          must match cartridge_sha256 in md-bench-baseline.json.
                          game-sound.z80 needs sjasm. For the built
                          cartridges, see the pull request.
     TOP_MCD_FIXTURE_DIR  output of testroms/mcd/build.sh
     TOP_X32_CORPUS       private folder of images, each file named by the SHA-1
                          of its content; the hashes are in
                          tools/top-bench/src/x32.rs
3. Run it at the same commit, on a CPU whose sibling is idle:
     tools/md-tower-record.py --commit SHA --cpu CPU --binaries target/release
   --only limits it to some sections. The file is saved after each section, so
   an interrupted run continues with the sections that are left.
4. Edit the notes by hand (`commit_note`, `suspects`, `note`). The tool keeps
   them and never touches `sh2_pair_bench`, which is another build recipe.

Judge a step on the sinks rows and the session rows together. When only one of
them jumps, check first whether the compiler inlined something differently: that
alone has moved the session rows by 1.5% (#2211).

The tool stops if a machine names a wrapper combination outside invariant I-1.
Host instruction counts depend on the compiler and the processor: compare only
rows with the same `rustc`, `profile` and `host_cpu`.
"""
import argparse
import datetime
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

TOOLS = Path(__file__).resolve().parent
SECTIONS = ("specialisations", "md_bench_gate", "x32_bench", "x32_play_price")
MEDIA = {
    "md_bench_gate": ("TOP_MD_TESTROM_DIR",),
    "x32_bench": ("TOP_MCD_FIXTURE_DIR", "TOP_X32_CORPUS"),
    "x32_play_price": ("TOP_X32_CORPUS",),
}
X32_RUNS = 3
# One type serves the scheduler for every console with a unit on an edge
# (crates/top-core/src/md/attached.rs). Invariant I-1 keeps the names its four
# wrappers had, so a baseline from before that type still compares.
EDGES = {
    "ConsoleSlot, CdEdge": "DevicesCd",
    "AdapterEdge, NoExpansion": "Devices32x",
    "AdapterEdge, CdEdge": "Devices32xCd",
}


def wrapper_name(symbol):
    """The I-1 name of a scheduler wrapper; other types keep their last segment."""
    name = re.sub(r"\b\w+::", "", symbol)
    match = re.fullmatch(r"Attached<(\w+)(?:<([^<>]*)>)?, (\w+)(?:<([^<>]*)>)?>", name)
    if not match:
        return name
    slot, slot_flags, expansion, expansion_flags = match.groups()
    pair = EDGES.get(f"{slot}, {expansion}")
    if pair is None:
        return name
    if pair == "Devices32xCd":
        play, pac = expansion_flags.split(", ")
        slot_play, _ = slot_flags.split(", ")
        # A pair the model does not admit keeps its full name and fails I-1.
        if play != slot_play or pac != "false":
            return name
    return f"{pair}<{slot_flags or expansion_flags}>"


def load(name):
    spec = importlib.util.spec_from_file_location(name.replace("-", "_"), TOOLS / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def combinations(binary):
    """`wrapper LOOKAHEAD PBC` of every surviving run_window symbol."""
    prefix = "<top_core::md::scheduler::Runtime<"
    found = set()
    for line in subprocess.check_output(["nm", "-C", binary], text=True).splitlines():
        match = re.match(r"[0-9a-f]* *[tTwW] (.*::run_window::<(true|false)>)$", line)
        if not match or not match[1].startswith(prefix):
            continue
        symbol, arguments, depth = match[1], [], 1
        start = at = len(prefix)
        while depth:
            c = symbol[at]
            if c in "<(":
                depth += 1
            elif c == ")" or (c == ">" and symbol[at - 1] != "-"):
                depth -= 1
            if depth == 0 or (c == "," and depth == 1):
                arguments.append(symbol[start:at].strip())
                start = at + 1
            at += 1
        wrapper = wrapper_name(arguments[0])
        pbc = "true" if len(arguments) > 3 else "false"
        found.add(f"{wrapper} {match[2]} {pbc}")
    return found


def specialisations(section, binaries, _cpu):
    for name, row in section["binaries"].items():
        out = subprocess.check_output(
            [TOOLS / "md-tower-specialisations.sh", binaries / name], text=True).splitlines()
        loops = re.fullmatch(r"run_window distinct (\d+) symbols (\d+)", out[1])
        n0 = int(out[0].split()[1])
        print(f"{name}: N {row['n0']} -> {n0}", flush=True)
        row.pop("n0_reason", None)  # It explains a value that was not measured.
        row.update(
            binary_sha256=sha256(binaries / name), n0=n0,
            run_window={"distinct": int(loops[1]), "symbols": int(loops[2])},
            per_wrapper={wrapper: int(count) for count, wrapper in
                         (line.split(None, 1) for line in out[2:])})
    invariant = section["invariant_i1"]
    found, expected = combinations(binaries / "topemu"), set(invariant["combinations"])
    if found != expected:
        raise SystemExit(f"Invariant I-1 differs. New: {sorted(found - expected)}. "
                         f"Missing: {sorted(expected - found)}")
    invariant.update(observed_combinations=len(found), matches=True)


def md_bench_gate(section, binaries, cpu):
    gate = load("md-bench-gate")
    baseline = json.loads((TOOLS / "md-bench-baseline.json").read_text())
    media = Path(os.environ["TOP_MD_TESTROM_DIR"])
    for name in gate.CARTRIDGES:
        if sha256(media / name) != baseline["cartridge_sha256"][name]:
            raise SystemExit(f"{name} does not match the cartridge hash of md-bench-baseline.json")
    seconds, old = gate.md_profile.GATE_SECONDS, baseline["median_instructions"]
    rows, over = {}, []
    medians = gate.measure(str(binaries / "md-bench"), cpu)
    for name, median in medians.items():
        row = rows[name] = {"median_instructions": median}
        if budget := gate.RESOLVER_BUDGETS.get(name):
            row["per_field"] = round(median / (seconds * gate.md_profile.FIELDS_PER_SECOND), 2)
            row["budget_per_field"] = budget
            if row["per_field"] > budget:
                over.append(name)
        else:
            row["per_emulated_second"] = round(median / seconds, 2)
        if name in old:
            row["change_from_md_bench_baseline_percent"] = round((median / old[name] - 1) * 100, 2)
            if median * 100 > old[name] * 101:
                over.append(name)
    # The gate allows a session 2% over the same machine with sinks only.
    for name, sink in (("full-session", "full-sinks"), ("game-session", "game-sinks")):
        rows[name]["over_sinks_percent"] = round((medians[name] / medians[sink] - 1) * 100, 2)
        if medians[name] * 100 > medians[sink] * 102:
            over.append(name)
    section["rows"] = rows
    section["over_the_limit"] = over


def x32_bench(section, binaries, cpu):
    profile = load("md-profile")
    os.environ.pop("TOP_X32_WARMUP", None)
    for name, row in section["rows"].items():
        profile.WORKLOADS += (name,)
        with tempfile.TemporaryDirectory() as folder:
            os.environ["TOP_X32_REPORT"] = report = str(Path(folder) / "report.json")
            count = profile.gate_count(str(binaries / "x32-bench"), name,
                                       seconds=row["fields"], runs=X32_RUNS, cpu=cpu)
            guest = json.loads(Path(report).read_text())
        program = guest.get("identities_sha1", {}).get("cart") or guest.get("payload_sha1")
        if program != row["program_sha1"]:
            raise SystemExit(f"{name}: program {program} differs from {row['program_sha1']}")
        per_field = round(count["median"] / row["fields"], 1)
        state = "same" if guest["final_hash"] == row["final_hash"] else "CHANGED"
        print(f"{name}: {row['per_field']:,.1f} -> {per_field:,.1f} per field "
              f"({per_field / row['per_field'] - 1:+.2%}), final state {state}", flush=True)
        row.update(warmup_fields=guest["warmup_fields"], median_instructions=count["median"],
                   per_field=per_field, final_hash=guest["final_hash"])
        if guest.get("native_digests"):
            row["native_digests"] = guest["native_digests"]


def x32_play_price(section, binaries, cpu):
    os.environ.pop("TOP_X32_REPORT", None)
    for name, row in section["rows"].items():
        with tempfile.TemporaryDirectory() as folder:
            price = json.loads(subprocess.check_output(
                [sys.executable, TOOLS / "x32-play-price.py", binaries / "x32-bench",
                 Path(folder) / "guest.json", "--cpu", str(cpu), "--row", name], text=True))
        row.update(
            fields=price["fields"], instructions=price["instructions"], samples=price["samples"],
            millions_per_field={part: round(value, 2) for part, value in
                                sorted(price["millions_per_field"].items())},
            final_hash=price["guest"]["final_hash"])
        print(f"{name}: {row['millions_per_field']}", flush=True)


def host_cpu():
    for line in Path("/proc/cpuinfo").read_text().splitlines():
        if line.startswith("model name"):
            return line.split(":", 1)[1].strip()
    return "unknown"


def main():
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--commit", required=True, help="commit the binaries were built from")
    parser.add_argument("--cpu", type=int, required=True)
    parser.add_argument("--binaries", type=Path, required=True, help="folder with the binaries")
    parser.add_argument("--only", nargs="+", choices=SECTIONS, default=SECTIONS)
    parser.add_argument("--baseline", type=Path, default=TOOLS / "md-tower-baseline.json")
    args = parser.parse_args()
    if not re.fullmatch(r"[0-9a-f]{40}", args.commit):
        parser.error("--commit needs the full 40-digit hash")
    missing = sorted({name for section in args.only for name in MEDIA.get(section, ())
                      if not Path(os.environ.get(name) or "/nonexistent").is_dir()})
    if missing:
        parser.error("these variables must name a folder: " + ", ".join(missing))
    binaries = args.binaries.resolve(strict=True)
    document = json.loads(args.baseline.read_text())
    toolchain = {"rustc": subprocess.check_output(["rustc", "--version"], text=True).strip(),
                 "host_cpu": host_cpu()}
    for section in args.only:
        print(f"== {section}", flush=True)
        globals()[section](document[section], binaries, args.cpu)
        document[section]["commit"] = args.commit
        document[section].pop("stale", None)
        document.update(date=datetime.date.today().isoformat(), **toolchain)
        if all(document[name].get("commit") == args.commit for name in SECTIONS):
            document["commit"] = args.commit
        args.baseline.write_text(json.dumps(document, indent=2, ensure_ascii=False) + "\n")


if __name__ == "__main__":
    main()
