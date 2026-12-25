#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Compare the ARM decode rows of `top_arm::v6` with LLVM's disassembler.

    python3 tools/arm_v6_decode_compare.py [--llvm-mc PATH] [--show-lenient]

A recorded procedure, not a test: it needs `llvm-mc` (built with the ARM target) on the
machine, and no part of LLVM is in this repository. It reads the rows from
`crates/top-arm/src/v6/decode.rs`, builds words from a fixed seed (random words inside each
row, the same words with one fixed bit flipped, random words of the whole space) and
compares names.

It fails when a word gets two different names, when LLVM knows an ARMv5T to ARMv6K addition
that the table misses, or when a row outside LENIENT accepts a word LLVM refuses. Expected
differences: LLVM prints LDRD and STRD with an odd Rd, which ARM DDI 0100I calls UNDEFINED;
the rows in LENIENT tolerate reserved fields and unpredictable registers, or hold
coprocessors 10 and 11, which LLVM keeps for VFP.
"""
import argparse
import collections
import pathlib
import random
import re
import subprocess
import sys

DECODE = pathlib.Path(__file__).resolve().parent.parent / "crates/top-arm/src/v6/decode.rs"
ROW = re.compile(
    r"row\(\s*(0x\w+),\s*(\w+),\s*\"([^\"]+)\",\s*Arch::\w+,\s*Class::\w+,?\s*\)", re.S
)
PARALLEL = 0x0600_0010
PREFIXES = {1: "s", 2: "q", 3: "sh", 5: "u", 6: "uq", 7: "uh"}
OPERATIONS = {0: "add16", 1: "asx", 2: "sax", 3: "sub16", 4: "add8", 7: "sub8"}

# LLVM's names for the ARMv5T to ARMv6K additions. Written out, not derived from the rows,
# so that a row that disappears is noticed.
IN_SCOPE = re.compile(
    r"blx|bxj|bkpt|clz|pld|clrex|setend|cps(ie|id)?|(srs|rfe)(ia|ib|da|db)|(cdp|mcr|mrc)2"
    r"|(ldc|stc)2l?|m(crr|rrc)2?|qd?(add|sub)|sml(a|al)[bt][bt]|smul[bt][bt]|sm(la|ul)w[bt]"
    r"|ldrd|strd|(ldr|str)ex[bhd]?|umaal|rev(16|sh)?|[su]sat(16)?|sel|pkh(bt|tb)"
    r"|[su]xta?(b16|b|h)|sm(la|ls|ua|us)dx?|sml[as]ldx?|smml[as]r?|smmulr?|usada?8"
    r"|(s|q|sh|u|uq|uh)(add16|add8|sub16|sub8|asx|sax)"
)

# Rows that may accept words LLVM refuses (module text).
LENIENT = {
    "CPS", "LDRD", "STRD", "LDREXD", "STREXD", "SMULxy", "SMULWy", "parallel add/sub",
    "CDP2", "MCR2", "MRC2", "MCRR", "MRRC", "MCRR2", "MRRC2",
    "LDC2 offset or pre-indexed", "LDC2 upward", "LDC2 downward",
    "STC2 offset or pre-indexed", "STC2 upward", "STC2 downward",
}


def arm_rows():
    """The rows of `ARM_ROWS` as (mask, value, name)."""
    text = DECODE.read_text(encoding="utf-8")
    table = text[text.index("pub const ARM_ROWS") : text.index("pub const THUMB_ROWS")]
    rows = []
    for mask, value, name in ROW.findall(table):
        value = PARALLEL if value == "PARALLEL_VALUE" else int(value, 16)
        rows.append((int(mask, 16), value, name))
    return rows


def is_unconditional(mask, value):
    return mask >> 28 == 0xF and value >> 28 == 0xF


def lookup(rows, word):
    """The rule of `lookup_arm`: the first matching row, or None."""
    for mask, value, name in rows:
        if word & mask != value:
            continue
        if (word >> 28 == 0xF) != is_unconditional(mask, value):
            return None
        if value == PARALLEL and (
            word >> 20 & 7 not in PREFIXES or word >> 5 & 7 not in OPERATIONS
        ):
            return None
        return name
    return None


def pattern(name, word):
    """What LLVM may call an instruction of row `name`."""
    if name == "parallel add/sub":
        return PREFIXES[word >> 20 & 7] + OPERATIONS[word >> 5 & 7]
    first = name.split()[0]
    if first.endswith("xy"):
        return first[:-2].lower() + "[bt][bt]"
    if first.endswith("y"):
        return first[:-1].lower() + "[bt]"
    if first in ("SRS", "RFE"):
        return first.lower() + "(ia|ib|da|db)"
    if first == "CPS":
        return "cps(ie|id)?"
    names = "|".join(part.lower() for part in first.split("/"))
    return f"({names})[xrl]?"


def words(rows):
    rng = random.Random(7)
    out = []
    for mask, value, _ in rows:
        for _ in range(400):
            word = value | (rng.getrandbits(32) & ~mask & 0xFFFF_FFFF)
            if not is_unconditional(mask, value):
                word = (word & 0x0FFF_FFFF) | 0xE000_0000
            fixed = [bit for bit in range(28) if mask >> bit & 1]
            out += [word, word ^ (1 << rng.choice(fixed))]
    out += [rng.getrandbits(28) | rng.choice([0xE000_0000, 0xF000_0000]) for _ in range(20000)]
    return out


def disassemble(llvm_mc, batch):
    """LLVM's mnemonic for each word it decodes as ARMv6K."""
    lines = (" ".join(f"0x{byte:02x}" for byte in word.to_bytes(4, "little")) for word in batch)
    run = subprocess.run(
        [llvm_mc, "-disassemble", "-triple=armv6k", "-show-encoding"],
        input="\n".join(lines), capture_output=True, text=True, check=False,
    )
    found = {}
    for name, code in re.findall(r"^\s*(\S+).*?@ encoding: \[([^\]]+)\]", run.stdout, re.M):
        found[int.from_bytes(bytes(int(b, 16) for b in code.split(",")), "little")] = name
    return found


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--llvm-mc", default="llvm-mc")
    parser.add_argument("--show-lenient", action="store_true")
    options = parser.parse_args()
    rows = arm_rows()
    batch = words(rows)
    llvm = disassemble(options.llvm_mc, batch)
    if len(llvm) < len(batch) // 4:
        sys.exit("llvm-mc decoded almost nothing: is the ARM target built in?")
    failures, lenient, agreed, odd = [], collections.Counter(), 0, 0
    for word in batch:
        ours, theirs = lookup(rows, word), llvm.get(word)
        if ours and theirs:
            if re.fullmatch(pattern(ours, word), theirs):
                agreed += 1
            else:
                failures.append(f"{word:08x}: table {ours}, LLVM {theirs}")
        elif ours:
            lenient[ours] += 1
            if ours not in LENIENT:
                failures.append(f"{word:08x}: only the table knows it, as {ours}")
        elif theirs and IN_SCOPE.fullmatch(theirs):
            if theirs in ("ldrd", "strd") and word >> 12 & 1:
                odd += 1
            else:
                failures.append(f"{word:08x}: missing from the table, LLVM {theirs}")
    print(f"{len(rows)} rows, {len(batch)} words, {len(llvm)} distinct words decoded by LLVM")
    print(f"same name {agreed}, odd-Rd LDRD/STRD {odd}, only this table {sum(lenient.values())}")
    if options.show_lenient:
        for name, count in sorted(lenient.items()):
            print(f"  {name}: {count}")
    print("\n".join(failures[:40]) or "no disagreement")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
