# SPDX-License-Identifier: MPL-2.0
# Create the memory blocks of a Mega Drive family processor, then its marks.
# @category TopEmu
# @runtime PyGhidra
"""Read md.segments JSON as data. See docs/tools/mcp.md.

    ghidra_md.py RECIPE              create the blocks in an empty program
    ghidra_md.py RECIPE --marks      after loading bytes: names, code and data
    ghidra_md.py RECIPE BLOCK FILE...  import v2 evidence into one block
"""

import json
import sys
from collections import Counter
from pathlib import Path

try:
    _HERE = Path(__file__).resolve().parent
except NameError:
    _HERE = Path(str(getSourceFile().getAbsolutePath())).parent  # noqa: F821
if str(_HERE) not in sys.path:
    sys.path.insert(0, str(_HERE))

import ghidra_import  # noqa: E402
import ghidra_recipe  # noqa: E402
import topemu_interchange as interchange  # noqa: E402

Refused = interchange.Refused
SCHEMA = "topemu.md.segments/1"  # bookmark category, not a file format
FORM = ghidra_recipe.Format(
    title="Mega Drive family segment map",
    schema="topemu.md.ghidra/1",
    boards=("md", "mcd", "32x", "32xcd"),
    limits={
        "68000:BE:32:default": 1 << 24,
        "z80:LE:16:default": 1 << 16,
        "SuperH:BE:32:SH-2": 1 << 30,
    },
    optional=frozenset(("bank", "generation", "access", "linear")),
    max_bytes=8 * 1024 * 1024,
)
MARKS = {"names": 16384, "code": 65536, "data": 65536}


def _place(blocks, mark, count):
    """Check one mark against its block and return its address."""
    index, at = mark[:2]
    if type(index) is not int or type(at) is not int or type(count) is not int:
        raise Refused("invalid mark integer")
    if not 0 <= index < len(blocks) or count < 1:
        raise Refused("invalid mark block or length")
    row = blocks[index]
    if not row["base"] <= at or at + count > row["base"] + row["length"]:
        raise Refused("mark outside its block")
    return interchange.Address(row["name"] if row["overlay"] else "", at)


def check_marks(recipe):
    """Return names, code and data by address. Refuse the file on any error."""
    marks = recipe.get("marks")
    if not isinstance(marks, dict) or marks.keys() != MARKS.keys():
        raise Refused("invalid marks")
    found = {}
    for kind, most in MARKS.items():
        rows = marks[kind]
        width = 2 if kind == "code" else 3
        if not isinstance(rows, list) or len(rows) > most:
            raise Refused(f"invalid {kind} count")
        found[kind] = {}
        for mark in rows:
            if not isinstance(mark, list) or len(mark) != width:
                raise Refused(f"invalid {kind} mark")
            count = mark[2] if kind == "data" else 1
            at = _place(recipe["blocks"], mark, count)
            if at in found[kind]:
                raise Refused(f"repeated {kind} mark")
            value = mark[-1] if width == 3 else None
            if kind == "names" and (
                not isinstance(value, str) or not 1 <= len(value) <= 256
            ):
                raise Refused("invalid name")
            found[kind][at] = value
    return found


def apply_marks(host, recipe):
    """One transaction. A name Ghidra refuses stays readable in its bookmark."""
    marks = check_marks(recipe)
    places = sorted(set().union(*marks.values()))
    missing = next((at for at in places if not host.is_mapped(at)), None)
    if missing is not None:
        raise Refused(f"no memory at {missing}. Create the blocks first")
    counts = Counter()
    with host.transaction():
        for at in places:
            groups = {}
            if at in marks["code"]:
                groups["observed"] = ["code"]
                counts[f"instruction {host.instruction(at)}"] += 1
            elif at in marks["data"]:
                groups["observed"] = [f"data length={marks['data'][at]}"]
            if at in marks["names"]:
                name = marks["names"][at]
                groups["user"] = [f"label={json.dumps(name)}"]
                counts[f"label {host.label(at, name)}"] += 1
            counts[f"note {host.note(at, SCHEMA, groups)}"] += 1
    return [f"{what}: {count}" for what, count in sorted(counts.items())]


def run(host, args):
    if args[1:] == ["--marks"]:
        return apply_marks(host, ghidra_recipe.load(args[0], host, FORM))
    return ghidra_recipe.run(host, args, FORM)


def main():
    args = [str(arg) for arg in getScriptArgs()]  # noqa: F821
    if not args:
        file = askFile(FORM.title, "Create blocks")  # noqa: F821
        args = [str(file.getAbsolutePath())]
    host = ghidra_import.GhidraHost(currentProgram, ghidra_import._api())  # noqa: F821
    for line in run(host, args):
        print(line)


if __name__ == "__main__":
    main()
