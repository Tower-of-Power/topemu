# SPDX-License-Identifier: MPL-2.0
# Create Neo Geo memory blocks or import v2 evidence into one chosen block.
# @category TopEmu
# @runtime PyGhidra
"""Read neogeo.ghidra JSON as data. Never load a file named by the guest."""

import json
import re
import sys
from pathlib import Path

try:
    _HERE = Path(__file__).resolve().parent
except NameError:
    _HERE = Path(str(getSourceFile().getAbsolutePath())).parent  # noqa: F821
if str(_HERE) not in sys.path:
    sys.path.insert(0, str(_HERE))

import ghidra_import  # noqa: E402
import topemu_interchange as interchange  # noqa: E402

Refused = interchange.Refused
MAX_BYTES = 256 * 1024
LIMITS = {"68000:BE:32:default": 1 << 24, "z80:LE:16:default": 1 << 16}
REQUIRED = {"name", "store", "base", "offset", "length", "overlay"}
OPTIONAL = {"bank", "generation", "segment", "writer", "edge", "request_label"}


def decimal(text):
    return (
        isinstance(text, str)
        and re.fullmatch(r"0|[1-9][0-9]{0,19}", text)
        and int(text) <= interchange.U64_MAX
    )


def validate(data, language):
    if len(data) > MAX_BYTES:
        raise Refused("recipe exceeds 256 KiB")
    recipe = interchange.parse(data)
    if (
        not isinstance(recipe, dict)
        or recipe.get("schema") != "topemu.neogeo.ghidra/1"
        or recipe.get("board") not in ("aes", "mvs", "cd")
        or not decimal(recipe.get("cut"))
        or language not in LIMITS
        or recipe.get("language") != language
    ):
        raise Refused("wrong program language or recipe")
    history = recipe.get("history")
    if history is not None and (
        not isinstance(history, dict) or not decimal(history.get("cut"))
    ):
        raise Refused("invalid history cut")
    blocks = recipe.get("blocks")
    if not isinstance(blocks, list) or not 1 <= len(blocks) <= 512:
        raise Refused("invalid block count")
    names, spans = set(), []
    for row in blocks:
        if not isinstance(row, dict) or not REQUIRED <= row.keys() <= REQUIRED | OPTIONAL:
            raise Refused("invalid block fields")
        name = row["name"]
        if not isinstance(name, str) or not re.fullmatch(r"[A-Z][A-Z0-9_]{0,62}", name):
            raise Refused("invalid block name")
        if name in names:
            raise Refused("duplicate block name")
        names.add(name)
        for key in ("store", "base", "offset", "length"):
            if type(row[key]) is not int or row[key] < 0:
                raise Refused("invalid block integer")
        end = row["base"] + row["length"]
        if (
            type(row["overlay"]) is not bool
            or row["store"] > 65535
            or not row["length"]
            or end > LIMITS[language]
            or row["offset"] + row["length"] > 1 << 32
        ):
            raise Refused("invalid block extent")
        if not row["overlay"]:
            spans.append((row["base"], end))
        for key in OPTIONAL & row.keys():
            text = row[key]
            if not isinstance(text, str) or not 1 <= len(text) <= 128:
                raise Refused("invalid block metadata")
            if key not in ("writer", "request_label") and not decimal(text):
                raise Refused("invalid decimal")
    spans.sort()
    if any(left[1] > right[0] for left, right in zip(spans, spans[1:])):
        raise Refused("overlapping default blocks")
    return recipe


def create(host, blocks):
    """Use a fresh program. A collision or renamed overlay rolls back the map."""
    memory = host.program.getMemory()
    factory = host.program.getAddressFactory()
    default = factory.getDefaultAddressSpace()
    with host.transaction():
        for row in blocks:
            name = row["name"]
            if memory.getBlock(name) is not None or factory.getAddressSpace(name) is not None:
                raise Refused(f"block or space already exists: {name}")
            block = memory.createUninitializedBlock(
                name, default.getAddress(row["base"]), row["length"], row["overlay"]
            )
            if row["overlay"] and str(block.getStart().getAddressSpace().getName()) != name:
                raise Refused(f"unexpected overlay name for {name}")
            block.setComment("TopEmu " + json.dumps(row, sort_keys=True))


def bind_block(document, recipe, row):
    """Translate a filtered physical interval, including negative base deltas.

    A v2 --map binds a whole store once. A ZMC bank may start at a physical
    offset larger than its CPU address. Never wrap the delta or guess which
    alias to use. Check complete rows before asking the v2 planner to place them.
    """
    capture = recipe.get("history") or recipe
    if document.snapshot["cut"]["edge"] != capture["cut"]:
        raise Refused("recipe and evidence have different cuts")
    if "generation" not in row:
        raise Refused("select an installed generation")
    image = row["store"], int(row["generation"])
    if image not in document.images:
        raise Refused("block is not in this selection")
    first = row["offset"]
    end = first + row["length"]
    if end > int(document.stores[image[0]]["byte_len"]):
        raise Refused("block exceeds the selected store")
    for item in document.rows:
        at = item["location"]
        if (at["store"], int(at["generation"])) == image and not (
            first <= int(at["start"]) < int(at["end"]) <= end
        ):
            raise Refused("filter the export to the selected block")
    space = row["name"] if row["overlay"] else ""
    return {image: interchange.Address(space, row["base"] - first)}


def main():
    args = [str(arg) for arg in getScriptArgs()]  # noqa: F821
    if not args:
        file = askFile("Neo Geo Ghidra recipe", "Create blocks")  # noqa: F821
        args = [str(file.getAbsolutePath())]
    host = ghidra_import.GhidraHost(currentProgram, ghidra_import._api())  # noqa: F821
    with open(args[0], "rb") as source:
        recipe = validate(source.read(MAX_BYTES + 1), str(host.program.getLanguageID()))
    blocks = recipe["blocks"]
    if len(args) == 1:
        create(host, blocks)
        return
    if len(args) < 3:
        raise Refused("use RECIPE [BLOCK FILE...]")
    row = next((b for b in blocks if b["name"] == args[1]), None)
    if row is None:
        raise Refused("unknown recipe block")
    document = interchange.load_files(args[2:])
    work = interchange.plan(document, bind_block(document, recipe, row))
    for line in interchange.report(document, work, *interchange.apply(work, host)):
        print(line)


if __name__ == "__main__":
    main()
