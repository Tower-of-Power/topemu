# SPDX-License-Identifier: MPL-2.0
"""Byte-free memory maps from TopEmu, shared by the Ghidra scripts of each board.

A recipe is data. Nothing in it is run and no file it names is opened. Every
field is checked before the first change to the program.
"""

import json
import re
from typing import NamedTuple

import topemu_interchange as interchange

Refused = interchange.Refused
MAX_BLOCKS = 512
REQUIRED = {"name", "store", "base", "offset", "length", "overlay"}
FREE_TEXT = ("writer", "request_label")
ACCESS = r"r[w-][x-]"


class Format(NamedTuple):
    """What one board family may write in its recipes."""

    title: str
    schema: str
    boards: tuple
    limits: dict  # language -> size of its address space
    optional: frozenset  # block fields besides REQUIRED
    max_bytes: int


def decimal(text):
    return (
        isinstance(text, str)
        and re.fullmatch(r"0|[1-9][0-9]{0,19}", text)
        and int(text) <= interchange.U64_MAX
    )


def _check_metadata(key, value):
    if key == "linear":
        if value is not False:
            raise Refused("invalid linear flag")
        return
    if not isinstance(value, str) or not 1 <= len(value) <= 128:
        raise Refused("invalid block metadata")
    if key == "access":
        if not re.fullmatch(ACCESS, value):
            raise Refused("invalid block access")
    elif key not in FREE_TEXT and not decimal(value):
        raise Refused("invalid decimal")


def validate(data, language, form):
    if len(data) > form.max_bytes:
        raise Refused(f"recipe exceeds {form.max_bytes // 1024} KiB")
    recipe = interchange.parse(data)
    if (
        not isinstance(recipe, dict)
        or recipe.get("schema") != form.schema
        or recipe.get("board") not in form.boards
        or not decimal(recipe.get("cut"))
        or language not in form.limits
        or recipe.get("language") != language
    ):
        raise Refused("wrong program language or recipe")
    for key in ("history", "evidence"):
        capture = recipe.get(key)
        if capture is not None and (
            not isinstance(capture, dict) or not decimal(capture.get("cut"))
        ):
            raise Refused(f"invalid {key} cut")
    blocks = recipe.get("blocks")
    if not isinstance(blocks, list) or not 1 <= len(blocks) <= MAX_BLOCKS:
        raise Refused("invalid block count")
    names, spans = set(), []
    for row in blocks:
        if (
            not isinstance(row, dict)
            or not REQUIRED <= row.keys() <= REQUIRED | form.optional
        ):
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
            or end > form.limits[language]
            or row["offset"] + row["length"] > 1 << 32
        ):
            raise Refused("invalid block extent")
        if not row["overlay"]:
            spans.append((row["base"], end))
        for key in form.optional & row.keys():
            _check_metadata(key, row[key])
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
            if "access" in row:
                block.setRead(True)
                block.setWrite(row["access"][1] == "w")
                block.setExecute(row["access"][2] == "x")
            block.setComment("TopEmu " + json.dumps(row, sort_keys=True))


def bind_block(document, recipe, row):
    """Translate a filtered physical interval, including negative base deltas.

    A v2 --map binds a whole store once. A bank may start at a physical
    offset larger than its CPU address. Never wrap the delta or guess which
    alias to use. Check complete rows before asking the v2 planner to place them.
    """
    capture = recipe.get("history") or recipe.get("evidence") or recipe
    if document.snapshot["cut"]["edge"] != capture["cut"]:
        raise Refused("recipe and evidence have different cuts")
    if row.get("linear") is False:
        raise Refused("the bytes of this block are not consecutive in their store")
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


def load(path, host, form):
    with open(path, "rb") as source:
        data = source.read(form.max_bytes + 1)
    return validate(data, str(host.program.getLanguageID()), form)


def run(host, args, form):
    """Create the blocks, or import v2 evidence into one of them."""
    recipe = load(args[0], host, form)
    blocks = recipe["blocks"]
    if len(args) == 1:
        create(host, blocks)
        return []
    if len(args) < 3:
        raise Refused("use RECIPE [BLOCK FILE...]")
    row = next((b for b in blocks if b["name"] == args[1]), None)
    if row is None:
        raise Refused("unknown recipe block")
    document = interchange.load_files(args[2:])
    work = interchange.plan(document, bind_block(document, recipe, row))
    return interchange.report(document, work, *interchange.apply(work, host))
