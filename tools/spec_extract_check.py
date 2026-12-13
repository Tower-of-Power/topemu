#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Validate the independent CPU specification extracts (Python standard library)."""
import itertools
import json
from pathlib import Path
import re
import sys

SPECS = Path(__file__).resolve().parents[1] / "docs/specs/md"
SPACES = {"base", "CB", "ED", "DD", "FD", "DDCB", "FDCB"}
MODES = "Dn An ind post pre disp idx absW absL pcDisp pcIdx imm".split()
READS = set("p ps rb rw rh rl fb fw fh fl rs vh vl vs a".split())
WRITES = set("wb ww wh wl wPCl wSR wPCh wIR wAL wSSW wAH".split())


def require(ok, message):
    if not ok:
        raise ValueError(message)


def unique(pairs):
    result = dict(pairs)
    require(len(result) == len(pairs), "duplicate JSON key")
    return result


def words(pattern, width, nonzero):
    require(isinstance(pattern, str) and re.fullmatch(f"[01a-z]{{{width}}}", pattern),
            f"invalid pattern {pattern}")
    require(nonzero is None or nonzero in pattern, "missing constrained field")
    for bits in itertools.product(*[c if c in "01" else "01" for c in pattern]):
        if nonzero is None or any(c == nonzero and b == "1" for c, b in zip(pattern, bits)):
            yield int("".join(bits), 2)


def affine(value):
    if type(value) is int and value >= 0:
        return value, 0
    match = re.fullmatch(r"(\d+)\+(\d+)\*k", str(value))
    require(match, f"invalid total {value}")
    return tuple(map(int, match.groups()))


def check_sequence(cpu, sequence, totals):
    require(sequence and sequence == " ".join(sequence.split()), f"bad sequence {sequence!r}")
    if cpu == "z80":
        ts = []
        for token in sequence.split():
            require(re.fullmatch(r"m[456]|f[345]|r[34]|w[35]|[uv]4|i[345]|a7|h[45]", token),
                    f"bad M-cycle {token}")
            ts.append(int(token[1:]))
        require(all(type(n) is int for n in totals) and totals == [sum(ts), len(ts)], sequence)
        return

    # Compare coefficients directly, including k=0, without trusting the stated loop bound.
    calculated = [[0, 0] for _ in range(3)]
    for term in sequence.split():
        body, _, repeat = term.removeprefix("!").partition("*")
        variable = repeat == "k"
        require(not repeat or variable or repeat.isdecimal(), term)
        n = 1 if variable or not repeat else int(repeat)
        for token in body.split("+"):
            require(token in READS | WRITES | {"i", "tas"}, f"bad bus event {token}")
            cost = 2 if token == "i" else 10 if token == "tas" else 4
            row = [cost, token in READS or token == "tas", token in WRITES or token == "tas"]
            for coefficients, increment in zip(calculated, row):
                coefficients[int(variable)] += n * increment
    require([affine(v) for v in totals] == list(map(tuple, calculated)),
            f"{sequence!r} disagrees with {totals}")


def check_base_timing(forms, sequences):
    # Table B is an independent set of printed totals for base instructions.
    # It lives in the Z80 crate header (crates/top-z80/src/lib.rs, section
    # 9.4); strip the //! doc-comment prefixes before parsing.
    source = Path(__file__).resolve().parents[1] / "crates/top-z80/src/lib.rs"
    lines = []
    for line in source.read_text().splitlines():
        if line.startswith("//! "):
            lines.append(line[4:])
        elif line == "//!":
            lines.append("")
        else:
            lines.append(line)
    table = "\n".join(lines).split("### 9.4 Table B", 1)[1]
    rows = re.findall(r"^\| \*\*[0-9A-F]\*\* \| (.*) \|$", table, re.M)[:16]
    require(len(rows) == 16, "missing Table B rows")
    for high, row in enumerate(rows):
        cells = row.split(" | ")
        require(len(cells) == 16, "truncated Table B row")
        for low, cell in enumerate(cells):
            form = forms[f"base.{high:x}{low:x}"]
            if cell == "—":
                require("next" in form, "expected a prefix transition")
                continue
            expected = sorted(map(int, cell.split("/")))
            actual = sorted(sequences[path][0] for path in form["paths"].values())
            require(actual == expected, f"Table B mismatch at {high:x}{low:x}")


def check(cpu):
    data = json.loads((SPECS / f"{cpu}.extract.json").read_text(), object_pairs_hook=unique)
    common = {"cpu", "version", "source", "confidence", "entries", "signals", "counts",
              "sequences", "forms"}
    expected = common | ({"im0"} if cpu == "z80" else {"exits", "iack"})
    require(data.keys() == expected, "missing or unrecognized document property")
    require(type(data["version"]) is int and data["version"] == 1 and data["cpu"] == cpu and data["source"], "bad header")
    require(data["confidence"] in {"official", "consensus", "hw-measured", "single-source", "unknown"},
            "invalid confidence")
    z80 = cpu == "z80"
    width = 8 if z80 else 16
    seen = {space: {} for space in SPACES} if z80 else {"base": {}}
    sequences = data["sequences"]
    for seq, totals in sequences.items():
        check_sequence(cpu, seq, totals)
    for low, high, definition in data["counts"].values():
        require(type(low) is int and type(high) is int and 0 <= low <= high and definition, "bad count")
    required = ({"HALT", "NMI", "IM0-RST", "IM1", "IM2"} if z80 else
                set("reset addressError busError interrupt trap illegal privilege trace lineA lineF "
                    "chkUpper chkNegative divideZero trapV".split()))
    require(set(data["entries"]) == required, "missing or unexpected exception entry")
    require(all(s in sequences for s in data["entries"].values()), "undefined entry path")
    if z80:
        require(set(data["signals"]) == {"BUSREQ", "INT", "NMI", "WAIT.memory", "WAIT.io",
                                         "WAIT.ack", "refresh"}, "missing sample rule")
        require(data["im0"] == dict(space="base", replaceFirst="ack", addT=2, addM=0), "bad IM0 rule")
    else:
        require(data["signals"]["IPL"]["marker"] == "!" and data["exits"], "missing IPL/exit rule")
    if z80:
        check_base_timing(data["forms"], sequences)
    else:
        fixed = {"reset": [40, 6, 0], "interrupt": [44, 5, 3], "addressError": [54, 4, 7],
                 "busError": [54, 4, 7], "trapV": [34, 5, 3], "divideZero": [38, 4, 3],
                 "chkNegative": [40, 4, 3], "chkUpper": [38, 4, 3]}
        for kind, path in data["entries"].items():
            require(sequences[path] == fixed.get(kind, [34, 4, 3]), f"{kind} entry totals")
    for name, form in data["forms"].items():
        allowed = {"pattern", "size", "paths", "count"}
        allowed |= {"space", "instruction", "operands", "next"} if z80 else {
            "privileged", "ea", "dst", "nonzero"}
        require(form.keys() <= allowed, f"{name}: unrecognized form property")
        require(isinstance(form["paths"], dict) and all(form["paths"]), name)
        require(form["size"] in {"B", "W", "L", "-"} and form["paths"], name)
        require("count" not in form or form["count"] in data["counts"], name)
        if z80:
            require(form["instruction"] and isinstance(form["operands"], list)
                    and all(isinstance(v, str) for v in form["operands"]), name)
            require("next" not in form or form["next"] in SPACES, name)
        else:
            require(all(form[k] in MODES for k in ("ea", "dst") if k in form), name)
            require(type(form.get("privileged", False)) is bool, name)
        for seq in form["paths"].values():
            require(seq in sequences and ("*k" not in seq or "count" in form), name)
            if not z80:
                require(seq.count("!") == (0 if name == "STOP.-" else 1), f"{name} sample contract")
        space = seen[form["space"] if z80 else "base"]
        patterns = form["pattern"]
        require(isinstance(patterns, (str, list)) and patterns, name)
        for pattern in [patterns] if isinstance(patterns, str) else patterns:
            for word in words(pattern, width, form.get("nonzero")):
                require(word not in space, f"{name} overlaps {space.get(word)} at {word:04x}")
                space[word] = name
    for space, decoded in seen.items():
        require(len(decoded) == 1 << width, f"{space}: incomplete coverage ({len(decoded)})")
    print(f"{cpu}: {sum(map(len, seen.values())):,} opcodes, {len(seen)} space(s), "
          f"{len(data['forms']):,} forms, {len(sequences)} distinct ordered sequences")


if __name__ == "__main__":
    try:
        for processor in ("m68000", "z80"):
            check(processor)
    except (KeyError, TypeError, ValueError) as error:
        sys.exit(f"spec extract check failed: {error}")
