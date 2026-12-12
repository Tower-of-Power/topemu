#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Compare spec sequences with hash-pinned SingleStepTests files."""
import argparse
import hashlib
import json
import os
import sys
from collections import Counter
from pathlib import Path

sys.dont_write_bytecode = True
from spec_extract_check import SPECS, check_sequence, words
from extract_vs_vectors_m68k import mcases, mcheck

MANIFESTS = SPECS.parents[2] / "corpus/singlestep"


def decode_table(spec):
    table = {}
    for name, form in spec["forms"].items():
        patterns = form["pattern"]
        for pattern in ([patterns] if isinstance(patterns, str) else patterns):
            for opcode in words(pattern, len(pattern), form.get("nonzero")):
                table[form.get("space", "base"), opcode] = name
    return table


def zpath(form, s, ram):
    paths = form["paths"]
    if len(paths) == 1:
        return next(iter(paths))
    op = form["instruction"].split()[0]
    if "repeat" in paths:
        repeat = s["b"] != 1
        if form["count"] == "block16":
            repeat = (s["b"] << 8 | s["c"]) != 1
            if op.startswith("CP"):
                repeat &= s["a"] != ram[s["h"] << 8 | s["l"]]
        return "repeat" if repeat else "final"
    if op == "DJNZ":
        taken = s["b"] != 1
    else:
        cc = form["operands"][0]
        bit = {"NZ": 6, "Z": 6, "NC": 0, "C": 0, "PO": 2, "PE": 2, "P": 7, "M": 7}[cc]
        taken = bool(s["f"] & (1 << bit)) == (cc in ("Z", "C", "PE", "M"))
    return "taken" if taken else "fallthrough"


def zdata_address(form, s, ram, opcode_pc, kind, index):
    """Address of the indexed data/stack/port cycle (index per direction)."""
    instruction = form["instruction"]
    op = instruction.split()[0]
    bc = s["b"] << 8 | s["c"]
    if kind in "uv":
        if "(n)" in instruction:
            return s["a"] << 8 | ram[(opcode_pc + 1) & 65535]
        return bc - (256 if kind == "v" and op != "OUT" else 0)
    if op in ("PUSH", "CALL", "RST"):
        return s["sp"] - 1 - index
    if op in ("POP", "RET", "RETI", "RETN"):
        return s["sp"] + index
    if "(SP)" in instruction:
        return s["sp"] + (index if kind == "r" else 1 - index)
    if "(nn)" in instruction:
        addr = ram[(opcode_pc + 1) & 65535] | ram[(opcode_pc + 2) & 65535] << 8
        return addr + index
    if "(IX+d)" in instruction or "(IY+d)" in instruction:
        disp_pc = opcode_pc + (-1 if form["space"] in ("DDCB", "FDCB") else 1)
        disp = ram[disp_pc & 65535]
        return s["ix" if "(IX+d)" in instruction else "iy"] + ((disp ^ 128) - 128)
    if "(BC)" in instruction:
        return bc
    if "(DE)" in instruction or (kind == "w" and op in ("LDI", "LDIR", "LDD", "LDDR")):
        return s["d"] << 8 | s["e"]
    return s["h"] << 8 | s["l"]


def zcheck(case, spec, table):
    s = case["initial"]
    ram = dict(s["ram"])
    pc = s["pc"]
    space = "base"
    discarded = 0
    for _ in range(65536):
        op = ram[pc]
        name = table[space, op]
        form = spec["forms"][name]
        if "next" not in form:
            break
        if space in ("DD", "FD") and op != 0xcb:
            discarded += 1
        space = form["next"]
        pc = (pc + (2 if space in ("DDCB", "FDCB") else 1)) & 65535
    else:
        raise ValueError("unterminated prefix chain")
    seq = ["m4"] * discarded + form["paths"][zpath(form, s, ram)].split()
    rows = case["cycles"]
    opcode_pc = pc
    offsets = Counter()
    pc = s["pc"]
    refresh = s["r"]
    t = 0
    for token in seq:
        kind, length = token[0], int(token[1:])
        pulse = {"m": "r-m-", "f": "r-m-", "r": "r-m-", "w": "-wm-", "u": "r--i",
                 "v": "-w-i", "i": "----"}[kind]
        bus_addr = None
        if kind in "rwuv":
            bus_addr = zdata_address(form, s, ram, opcode_pc, kind, offsets[kind]) & 65535
            offsets[kind] += 1
        for phase in range(length):
            pins = pulse if phase == (2 if kind in "uv" else 1) else "----"
            if t >= len(rows):
                return name, (t, token, "end")
            address, _, actual = rows[t]
            if pins != "----" and bus_addr is not None and bus_addr != address:
                return name, (t, token, "operand address/order")
            if pins != actual:
                return name, (t, pins, actual)
            if kind in "mf" and phase < 2 and address != pc:
                return name, (t, token, "PC")
            if kind == "m" and phase in (2, 3) and address != ((s["i"] << 8) | refresh):
                return name, (t, token, "refresh")
            t += 1
        if kind in "mf":
            pc = (pc + 1) & 65535
        if kind == "m":
            refresh = refresh & 128 | (refresh + 1) & 127
    return name, None if t == len(rows) else (t, "end", rows[t][2])


def run(cpu, root, details, strict):
    spec = json.loads((SPECS / (cpu + ".extract.json")).read_text())
    for sequence, totals in spec["sequences"].items():
        check_sequence(cpu, sequence, totals)
    table = decode_table(spec)
    checked, mismatches, first = Counter(), Counter(), {}
    unexpected = 0
    manifest = (MANIFESTS / (cpu + ".sha256")).read_text().splitlines()
    for entry in manifest:
        if entry.startswith("#") or not entry:
            continue
        digest, filename = entry.split("  ", 1)
        raw = (root / cpu / filename).read_bytes()
        if hashlib.sha256(raw).hexdigest() != digest:
            raise ValueError(f"hash mismatch: {filename}")
        cases, compare = (json.loads(raw), zcheck) if cpu == "z80" else (mcases(raw), mcheck)
        for index, case in enumerate(cases):
            name, diff = compare(case, spec, table)
            checked[name] += 1
            if diff:
                mismatches[name] += 1
                witness = (filename, index, *diff)
                known = (cpu == "m68000" and filename == "v1/TAS.json.bin"
                         and diff[1:] == ("tas", "split TAS read/idle/write"))
                unexpected += not known
                first.setdefault(name, witness)
                if details:
                    print(cpu, name, *witness, sep="\t", file=details)
    for name in sorted(spec["forms"]):
        print(cpu, name, checked[name], checked[name]-mismatches[name], mismatches[name],
              *first.get(name, ("-",) * 5), sep="\t")
    total, bad = checked.total(), mismatches.total()
    print(cpu, "TOTAL", total, total-bad, bad, sep="\t")
    return bad if strict else unexpected


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=os.environ.get("TOP_CORPUS_DIR"),
                        help="corpus root or its singlestep directory (default TOP_CORPUS_DIR)")
    parser.add_argument("--cpu", choices=["m68000", "z80"])
    parser.add_argument("--strict", action="store_true", help="also fail for the documented TAS split")
    parser.add_argument("--skip-absent", action="store_true")
    parser.add_argument("--differences", type=argparse.FileType("w"), help="every first difference, TSV")
    args = parser.parse_args()
    root = args.root
    if root and (root / "singlestep").is_dir():
        root = root / "singlestep"
    if not root or not root.exists() or (args.skip_absent and not any(
            (root / cpu).exists() for cpu in ("m68000", "z80"))):
        if args.skip_absent:
            print("SKIP: single-step corpus absent")
            return 0
        parser.error("provide --root or TOP_CORPUS_DIR")
    print("cpu\tform\tchecked\tmatches\tmismatches\tfirst_file\tvector_index\tposition\texpected\tactual")
    failures = 0
    for cpu in ([args.cpu] if args.cpu else ["m68000", "z80"]):
        failures += run(cpu, root, args.differences, args.strict)
    return int(failures != 0)


if __name__ == "__main__":
    sys.exit(main())
