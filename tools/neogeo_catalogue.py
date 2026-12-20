#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Generate the Neo Geo cartridge catalogue (F-NG-CONTENT, #889).

The specification is the module header of
crates/top-content/src/neogeo/catalogue.rs and the data policy in
docs/process/CLEAN-ROOM.md ("Third-party data in the repository"). This tool
reads only the fields the policy allows and writes two committed files:

  inventory.tsv   layer 1, one block per set and source (facts about media)
  recipes.tsv     layer 2, one recipe per software-list entry, drafted from
                  layer 1 and the hand-written review overlay (review.tsv)

and, on the user's machine only, a local FBNeo inventory that is never
committed (quirk 8).

usage:
  neogeo_catalogue.py generate --softlist XML --softlist-rev SHA
        [--arcade XML --arcade-rev SHA] --review FILE --out-dir DIR
  neogeo_catalogue.py check    (same arguments) compare DIR with a fresh run
  neogeo_catalogue.py fbneo    --dat XML --inventory FILE --out FILE

The tool is deterministic: the same inputs give the same bytes, whatever order
the input lists their entries in. It never copies source text: titles,
years and manufacturers are display facts; comments, identifiers, DIP and
input definitions, slot or driver assignments, emulation status and notes are
not read.
"""
import argparse
import hashlib
import re
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

INVENTORY_VERSION = 1
RECIPES_VERSION = 2

# Region names of layer 1 (catalogue.rs, "Layer 1: inventory row").
REGION_ORDER = ["P", "S", "M1", "M1-crypt", "VA", "VB", "C", "MCU", "PLD",
                "BIOS-P", "BIOS-M1", "BIOS-S", "BIOS-ZOOM"]
SOFTLIST_REGIONS = {
    "maincpu": "P", "fixed": "S", "audiocpu": "M1", "audiocrypt": "M1-crypt",
    "ymsnd:adpcma": "VA", "ymsnd:adpcmb": "VB", "sprites": "C", "mcu": "MCU",
}
ARCADE_REGIONS = {
    "maincpu": "P", "fixed": "S", "audiocpu": "M1", "audiocrypt": "M1-crypt",
    "ymsnd": "VA", "ymsnd.deltat": "VB", "ymsnd:adpcma": "VA",
    "ymsnd:adpcmb": "VB", "sprites": "C", "mcu": "MCU", "hd64180": "MCU",
    "pld": "PLD", "mainbios": "BIOS-P", "audiobios": "BIOS-M1",
    "fixedbios": "BIOS-S", "spritegen:zoomy": "BIOS-ZOOM",
}
BIOS_REGIONS = {"BIOS-P", "BIOS-M1", "BIOS-S", "BIOS-ZOOM"}
# The six regions a recipe builds (prepared-image tags 1 to 6).
CART_REGIONS = ["P", "S", "M1", "VA", "VB", "C"]
# Machine-selection inputs for the arcade list. They select; they are not stored.
ARCADE_SOURCEFILES = {"snk/neogeo.cpp", "snk/neopcb.cpp"}

# Source load flag -> TopEmu operation (layout.rs "Load operations").
LOADFLAG_OPS = {
    None: "Copy",
    "load16_word_swap": "WordSwap",
    "load16_byte": "Lane2",
    "load32_byte": "Lane4",
    "load32_word_swap": "WordLane4",
}
SUPPORT_LEVELS = ("runnable", "listed-only", "refused")
QUAL_STATUSES = ("identified-by-catalogue", "supported")
RECIPE_ID = re.compile(r"^[a-z0-9._-]{1,64}$")
TOKEN = re.compile(r"^[a-z0-9._-]{1,48}$")
HEX_SHA1 = re.compile(r"^[0-9a-f]{40}$")
HEX_SHA256 = re.compile(r"^[0-9a-f]{64}$")
HEX_CRC = re.compile(r"^[0-9a-f]{8}$")


class CatalogueError(Exception):
    """A user-facing failure; the tool prints it and exits with status 1."""


def parse_int(text, what):
    try:
        return int(text, 0)
    except (TypeError, ValueError):
        raise CatalogueError(f"{what}: not a number: {text!r}") from None


def clean_text(text):
    """Display text on one line with single spaces; tabs and newlines never survive."""
    return " ".join((text or "").split())


def hex_field(value, pattern, what):
    if value is None:
        return ""
    value = value.strip().lower()
    if not pattern.match(value):
        raise CatalogueError(f"{what}: malformed hash {value!r}")
    return value


class Member:
    """One member of a set as one source lists it."""

    def __init__(self, name, size, crc32, sha1, region, offset, chunks, flags):
        self.name = name
        self.size = size
        self.crc32 = crc32
        self.sha1 = sha1
        self.region = region
        self.offset = offset
        self.chunks = chunks  # list of (kind, offset, length[, value])
        self.flags = flags    # sorted list of "bad-dump" / "no-dump"

    def op_text(self):
        parts = []
        for chunk in self.chunks:
            if chunk[0] == "Skip":
                parts.append(f"Skip:{chunk[2]}")
            elif chunk[0] == "Fill":
                parts.append(f"Fill:{chunk[1]}:{chunk[2]}:{chunk[3]}")
            else:
                parts.append(f"{chunk[0]}:{chunk[1]}:{chunk[2]}")
        return ",".join(parts)


class SetRow:
    def __init__(self, source, rev, name, parent, bios_parent, title, year, manufacturer):
        self.source = source
        self.rev = rev
        self.name = name
        self.parent = parent
        self.bios_parent = bios_parent
        self.title = title
        self.year = year
        self.manufacturer = manufacturer
        self.members = []
        self.declared = {}  # region -> declared size (software list only)


def member_sort_key(member):
    order = REGION_ORDER.index(member.region)
    return (order, member.offset, member.name, member.sha1)


# ---------------------------------------------------------------- softlist


def read_softlist(path, rev):
    """Parse the MAME software list. Returns a list of SetRow (sorted by name)."""
    root = ET.parse(path).getroot()
    if root.tag != "softwarelist":
        raise CatalogueError(f"{path}: not a software list")
    sets = []
    seen = set()
    for software in root.findall("software"):
        name = software.get("name", "")
        if not RECIPE_ID.match(name):
            raise CatalogueError(f"software list: unusable set name {name!r}")
        if name in seen:
            raise CatalogueError(f"software list: set {name} appears twice")
        seen.add(name)
        row = SetRow(
            "mame-softlist", rev, name, software.get("cloneof", ""), "",
            clean_text(software.findtext("description")),
            clean_text(software.findtext("year")),
            clean_text(software.findtext("publisher")),
        )
        for part in software.findall("part"):
            for area in part.findall("dataarea"):
                tag = area.get("name", "")
                if tag not in SOFTLIST_REGIONS:
                    raise CatalogueError(f"{name}: unknown data area {tag!r}; review it before extending the tool")
                region = SOFTLIST_REGIONS[tag]
                row.declared[region] = parse_int(area.get("size"), f"{name} data area size")
                row.members.extend(read_dataarea(name, region, area))
        row.members.sort(key=member_sort_key)
        sets.append(row)
    sets.sort(key=lambda s: s.name)
    return sets


def read_dataarea(set_name, region, area):
    """Members of one data area in source order, continuation chunks folded in."""
    members = []
    current = None
    for rom in area.findall("rom"):
        flag = rom.get("loadflag")
        offset = parse_int(rom.get("offset", "0"), f"{set_name}/{region} offset")
        length = parse_int(rom.get("size"), f"{set_name}/{region} size")
        if flag == "continue":
            current = need_member(current, set_name, region, flag)
            current.chunks.append(("Continue", offset, length))
            current.size += length
        elif flag == "ignore":
            current = need_member(current, set_name, region, flag)
            current.chunks.append(("Skip", 0, length))
            current.size += length
        elif flag == "reload":
            current = need_member(current, set_name, region, flag)
            current.chunks.append(("Reload", offset, length))
        elif flag == "fill":
            value = parse_int(rom.get("value", "0"), f"{set_name}/{region} fill value")
            members.append(Member("", length, "", "", region, offset,
                                  [("Fill", offset, length, value)], []))
            current = None
        else:
            if flag not in LOADFLAG_OPS:
                raise CatalogueError(f"{set_name}/{region}: unknown load flag {flag!r}; review it before extending the tool")
            status = rom.get("status")
            flags = []
            if status == "baddump":
                flags.append("bad-dump")
            elif status == "nodump":
                flags.append("no-dump")
            elif status not in (None, "good"):
                raise CatalogueError(f"{set_name}/{region}: unknown status {status!r}")
            current = Member(
                rom.get("name", ""), length,
                hex_field(rom.get("crc"), HEX_CRC, f"{set_name} crc"),
                hex_field(rom.get("sha1"), HEX_SHA1, f"{set_name} sha1"),
                region, offset, [(LOADFLAG_OPS[flag], offset, length)], flags)
            if not current.name:
                raise CatalogueError(f"{set_name}/{region}: a member has no name")
            if "no-dump" not in flags and not (current.sha1 and current.crc32):
                raise CatalogueError(f"{set_name}/{current.name}: missing hash")
            members.append(current)
    return members


def need_member(current, set_name, region, flag):
    if current is None:
        raise CatalogueError(f"{set_name}/{region}: {flag} with no member before it")
    return current


# ------------------------------------------------------------------ arcade


def read_arcade(path, rev):
    """Parse the MAME arcade ROM list for the Neo Geo machines. Returns (sets, build)."""
    machines = {}
    build = ""
    for event, element in ET.iterparse(path, events=("start", "end")):
        if event == "start":
            if element.tag == "mame":
                build = element.get("build", "")
            continue
        if element.tag != "machine":
            continue
        if element.get("isdevice") != "yes" and element.get("sourcefile") in ARCADE_SOURCEFILES:
            if element.get("name") in machines:
                raise CatalogueError(f"arcade list: machine {element.get('name')} appears twice")
            machines[element.get("name")] = read_machine(element)
        element.clear()
    if not machines:
        raise CatalogueError(f"{path}: no Neo Geo machine found")
    sets = []
    for name, machine in machines.items():
        bios = ""
        walker = machine["romof"]
        guard = 0
        while walker and guard < 16:
            guard += 1
            parent = machines.get(walker)
            if parent is None:
                break
            if parent["isbios"]:
                bios = walker
                break
            walker = parent["romof"]
        row = SetRow("mame-arcade", rev, name, machine["cloneof"], bios,
                     machine["title"], machine["year"], machine["manufacturer"])
        row.members = sorted(machine["members"], key=member_sort_key)
        sets.append(row)
    sets.sort(key=lambda s: s.name)
    return sets, build


def read_machine(element):
    name = element.get("name", "")
    if not RECIPE_ID.match(name):
        raise CatalogueError(f"arcade list: unusable set name {name!r}")
    members = []
    for rom in element.findall("rom"):
        tag = re.sub(r"^cslot\d+:", "", rom.get("region", ""))
        if tag not in ARCADE_REGIONS:
            raise CatalogueError(f"{name}: unknown region {tag!r}; review it before extending the tool")
        region = ARCADE_REGIONS[tag]
        if region in BIOS_REGIONS and rom.get("merge") is not None:
            continue  # a copy of a member of the BIOS set, listed there
        status = rom.get("status")
        flags = []
        if status == "baddump":
            flags.append("bad-dump")
        elif status == "nodump":
            flags.append("no-dump")
        elif status not in (None, "good"):
            raise CatalogueError(f"{name}: unknown status {status!r}")
        size = parse_int(rom.get("size", "0"), f"{name} size")
        # The arcade list prints offsets in hex without a prefix and sizes in decimal.
        offset = parse_int("0x" + rom.get("offset", "0"), f"{name} offset")
        member = Member(
            rom.get("name", ""), size,
            hex_field(rom.get("crc"), HEX_CRC, f"{name} crc"),
            hex_field(rom.get("sha1"), HEX_SHA1, f"{name} sha1"),
            region, offset, [], flags)
        if not member.name:
            raise CatalogueError(f"{name}: a member has no name")
        members.append(member)
    return {
        "cloneof": element.get("cloneof", ""),
        "romof": element.get("romof", ""),
        "isbios": element.get("isbios") == "yes",
        "title": clean_text(element.findtext("description")),
        "year": clean_text(element.findtext("year")),
        "manufacturer": clean_text(element.findtext("manufacturer")),
        "members": members,
    }


# ---------------------------------------------------------------- inventory


def inventory_text(inputs, sets):
    """Layer 1 as text. `inputs` is a list of (source, rev, input_sha1, note)."""
    lines = [
        "# SPDX-License-Identifier: MPL-2.0",
        "# Neo Geo cartridge catalogue, layer 1: inventory per source (F-NG-CONTENT, #889).",
        "# Generated by tools/neogeo_catalogue.py. Do not edit; regenerate.",
        "# Facts about media only, as allowed by docs/process/CLEAN-ROOM.md.",
        f"# format inventory {INVENTORY_VERSION}",
    ]
    for source, rev, digest, note in inputs:
        lines.append(f"# input\t{source}\t{rev}\tsha1:{digest}\t{note}")
    lines.append("# S: source, rev, set, parent, bios_parent, title, year, manufacturer")
    lines.append("# M: name, size, crc32, sha1, region, offset, op, flags")
    for row in sorted(sets, key=lambda s: (s.source, s.name)):
        lines.append("\t".join(["S", row.source, row.rev, row.name, row.parent,
                                row.bios_parent, row.title, row.year, row.manufacturer]))
        for m in row.members:
            lines.append("\t".join([
                "M", m.name, str(m.size), m.crc32, m.sha1, m.region, str(m.offset),
                m.op_text(), ",".join(m.flags)]))
    return "\n".join(lines) + "\n"


# ------------------------------------------------------------------ review


class Review:
    """The hand-written layer 2 decisions (review.tsv)."""

    def __init__(self):
        self.support = {}     # set -> (level, reviewer, date)
        self.aliases = {}     # alias -> set
        self.board = {}
        self.bios = {}
        self.ngh = {}
        self.cart_ram = {}
        self.norm = {}        # (set, region) -> sha256
        self.transforms = {}  # set -> list
        self.devices = {}
        self.alias_of = {}
        self.qual = {}        # set -> (status, evidence_sha256)

    @staticmethod
    def parse(path):
        review = Review()
        for number, line in enumerate(Path(path).read_text(encoding="utf-8").splitlines(), 1):
            line = line.strip()
            if not line or line.startswith("#"):
                continue
            fields = line.split()
            where = f"{path}:{number}"
            kind, args = fields[0], fields[1:]
            if kind == "support" and len(args) == 4:
                if args[1] not in SUPPORT_LEVELS:
                    raise CatalogueError(f"{where}: unknown support level {args[1]!r}")
                if not TOKEN.match(args[2]) or not re.match(r"^\d{4}-\d{2}-\d{2}$", args[3]):
                    raise CatalogueError(f"{where}: reviewer must be a token and date YYYY-MM-DD")
                review.support[args[0]] = (args[1], args[2], args[3])
            elif kind == "alias" and len(args) == 2:
                if args[0] in review.aliases:
                    raise CatalogueError(f"{where}: alias {args[0]} is defined twice")
                review.aliases[args[0]] = args[1]
            elif kind == "board" and len(args) == 2:
                review.board[args[0]] = args[1]
            elif kind == "bios" and len(args) == 2:
                review.bios[args[0]] = args[1]
            elif kind == "ngh" and len(args) == 2:
                review.ngh[args[0]] = parse_int(args[1], where)
            elif kind == "cartram" and len(args) == 2:
                review.cart_ram[args[0]] = parse_int(args[1], where)
            elif kind == "norm" and len(args) == 3:
                if args[1] not in CART_REGIONS or not HEX_SHA256.match(args[2]):
                    raise CatalogueError(f"{where}: norm needs a region and a SHA-256")
                review.norm[(args[0], args[1])] = args[2]
            elif kind in ("transform", "device") and len(args) == 2:
                if not TOKEN.match(args[1]):
                    raise CatalogueError(f"{where}: bad token {args[1]!r}")
                target = review.transforms if kind == "transform" else review.devices
                target.setdefault(args[0], []).append(args[1])
            elif kind == "alias_of" and len(args) == 2:
                review.alias_of[args[0]] = args[1]
            elif kind == "qual" and len(args) == 3:
                if args[1] not in QUAL_STATUSES:
                    raise CatalogueError(f"{where}: unknown qual status {args[1]!r}")
                if args[2] != "-" and not HEX_SHA256.match(args[2]):
                    raise CatalogueError(f"{where}: qual evidence must be '-' or a SHA-256")
                if args[1] == "supported" and args[2] == "-":
                    raise CatalogueError(f"{where}: supported row requires an evidence SHA-256")
                review.qual[args[0]] = (args[1], args[2])
            else:
                raise CatalogueError(f"{where}: cannot read this line")
        return review


# ----------------------------------------------------------------- recipes


def recipe_id(set_name):
    ident = f"neogeo.{set_name}.r1"
    if not RECIPE_ID.match(ident):
        raise CatalogueError(f"recipe id {ident!r} is outside the grammar")
    return ident


def build_recipes(softlist_sets, review):
    """Layer 2 draft: one recipe per software-list entry."""
    names = {s.name for s in softlist_sets}
    for table, label in ((review.support, "support"), (review.board, "board"),
                         (review.bios, "bios"),
                         (review.ngh, "ngh"), (review.cart_ram, "cartram"),
                         (review.transforms, "transform"), (review.devices, "device"),
                         (review.alias_of, "alias_of"), (review.qual, "qual")):
        for key in table:
            if key not in names:
                raise CatalogueError(f"review: {label} names unknown set {key!r}")
    for (key, _region) in review.norm:
        if key not in names:
            raise CatalogueError(f"review: norm names unknown set {key!r}")
    for alias, target in review.aliases.items():
        if target not in names:
            raise CatalogueError(f"review: alias {alias!r} names unknown set {target!r}")
    for key, target in review.alias_of.items():
        if target not in names:
            raise CatalogueError(f"review: alias_of {key!r} names unknown set {target!r}")
    recipes = []
    for row in softlist_sets:
        if row.parent and row.parent not in names:
            raise CatalogueError(f"{row.name}: parent {row.parent!r} is not in the list")
        level, reviewer, date = review.support.get(row.name, ("listed-only", "", ""))
        qual_status, qual_evidence = review.qual.get(row.name, ("identified-by-catalogue", "-"))
        if qual_status == "supported" and level != "runnable":
            raise CatalogueError(f"review: qual {row.name!r} cannot be supported while support is {level!r}")
        notes = []
        regions = {}
        for m in row.members:
            regions.setdefault(m.region, []).append(m)
        flags_seen = {f for m in row.members for f in m.flags}
        notes.extend(sorted(flags_seen))
        if "M1-crypt" in regions:
            notes.append("audiocrypt-member")
        if "MCU" in regions:
            notes.append("mcu-member")
        recipes.append({
            "id": recipe_id(row.name),
            "set": row.name,
            "parent": row.parent,
            "support": level,
            "bios": review.bios.get(row.name, ""),
            "board": review.board.get(row.name, "standard"),
            "cart_ram": review.cart_ram.get(row.name, 0),
            "ngh": review.ngh.get(row.name),
            "alias_of": review.alias_of.get(row.name, ""),
            "transforms": list(dict.fromkeys(review.transforms.get(row.name, []))),
            "devices": sorted(review.devices.get(row.name, [])),
            "notes": notes,
            "provenance": (f"reviewed:{reviewer}:{date}" if reviewer else "draft")
                          + f";{row.source}@{row.rev}",
            "qual_status": qual_status,
            "qual_evidence": qual_evidence,
            "regions": regions,
            "declared": row.declared,
            "members": row.members,
            "norm": {r: h for (s, r), h in review.norm.items() if s == row.name},
        })
    return recipes


def recipes_text(inputs, recipes, softlist_sets, review):
    """Layer 2 as text."""
    lines = [
        "# SPDX-License-Identifier: MPL-2.0",
        "# Neo Geo cartridge catalogue, layer 2: recipes (F-NG-CONTENT, #889).",
        "# Generated by tools/neogeo_catalogue.py from inventory.tsv's source and review.tsv.",
        "# A recipe whose provenance is `draft` has not been reviewed: support stays",
        "# listed-only until review.tsv says otherwise (catalogue.rs quirk 9).",
        f"# format recipes {RECIPES_VERSION}",
    ]
    for source, rev, digest, note in inputs:
        if source == "mame-softlist":
            lines.append(f"# input\t{source}\t{rev}\tsha1:{digest}\t{note}")
    lines.append("# R: id, set, parent, bios, support, board, cart_ram, ngh, alias_of, transforms, devices, notes, provenance, qual_status, qual_evidence_sha256")
    lines.append("# G: region, declared size, normalized SHA-256")
    lines.append("# L: sha1, size, crc32, name, flags, op")
    lines.append("# A: alias, set")
    for alias in sorted(review.aliases):
        lines.append(f"A\t{alias}\t{review.aliases[alias]}")
    for r in sorted(recipes, key=lambda x: x["id"]):
        ngh = "" if r["ngh"] is None else str(r["ngh"])
        lines.append("\t".join([
            "R", r["id"], r["set"], r["parent"], r["bios"], r["support"], r["board"],
            str(r["cart_ram"]), ngh, r["alias_of"], ",".join(r["transforms"]),
            ",".join(r["devices"]), ",".join(r["notes"]), r["provenance"],
            r["qual_status"], r["qual_evidence"]]))
        for region in REGION_ORDER:
            members = r["regions"].get(region)
            if members is None:
                continue
            lines.append("\t".join(["G", region, str(r["declared"].get(region, 0)),
                                    r["norm"].get(region, "")]))
            for m in members:
                lines.append("\t".join(["L", m.sha1, str(m.size), m.crc32, m.name,
                                        ",".join(m.flags), m.op_text()]))
    return "\n".join(lines) + "\n"


KIND_EXTENT = {
    "Copy": lambda o, n: o + n - 1,
    "WordSwap": lambda o, n: o + n - 1,
    "Lane2": lambda o, n: o + 2 * (n - 1),
    "Lane4": lambda o, n: o + 4 * (n - 1),
    "WordLane4": lambda o, n: o + 4 * (n // 2 - 1) + 1,
}
MAX_REGION_BYTES = 128 * 1024 * 1024


def validate_recipe(recipe):
    """The checks of recipe.rs, so a bad catalogue never reaches the crate."""
    where = recipe["id"]
    for region, members in recipe["regions"].items():
        declared = recipe["declared"].get(region, 0)
        if declared > MAX_REGION_BYTES:
            raise CatalogueError(f"{where}/{region}: declared size is above the limit")
        for m in members:
            kind = m.chunks[0][0]
            consumed = 0
            for index, chunk in enumerate(m.chunks):
                name = chunk[0]
                if name == "Fill":
                    offset, length = chunk[1], chunk[2]
                    if length != m.size:
                        raise CatalogueError(f"{where}: fill size differs from its length")
                    use_kind = "Copy"
                elif name == "Skip":
                    consumed += chunk[2]
                    continue
                else:
                    offset, length = chunk[1], chunk[2]
                    use_kind = kind if name in ("Continue", "Reload") else name
                    if name == "Reload":
                        if length > m.size:
                            raise CatalogueError(f"{where}/{m.name}: reload is longer than the member")
                    else:
                        consumed += length
                if use_kind not in KIND_EXTENT:
                    raise CatalogueError(f"{where}/{m.name}: unknown interleave {use_kind}")
                if length == 0:
                    continue
                if use_kind in ("WordSwap", "WordLane4") and length % 2:
                    raise CatalogueError(f"{where}/{m.name}: word operation of odd length")
                if KIND_EXTENT[use_kind](offset, length) >= declared:
                    raise CatalogueError(f"{where}/{m.name}: operation writes past the declared size")
            if name_is_member(m) and consumed != m.size:
                raise CatalogueError(f"{where}/{m.name}: operations do not account for the member size")


def name_is_member(member):
    return member.chunks[0][0] != "Fill"


def duplicate_groups(recipes):
    """Recipes whose bytes, transforms and devices are identical (quirk 7)."""
    groups = {}
    for r in recipes:
        key = (
            tuple((region, r["declared"].get(region, 0),
                   tuple((m.sha1, m.size, m.op_text()) for m in members))
                  for region, members in sorted(r["regions"].items())),
            tuple(r["transforms"]), tuple(r["devices"]),
        )
        groups.setdefault(key, []).append(r)
    return sorted((sorted(g, key=lambda x: x["id"]) for g in groups.values() if len(g) > 1),
                  key=lambda g: g[0]["id"])


def check_duplicates(recipes):
    """Quirk 7. A reviewed recipe in an unlinked identical group is an error."""
    problems = []
    drafts = 0
    for group in duplicate_groups(recipes):
        linked = {r["id"] for r in group if r["alias_of"]}
        roots = [r for r in group if not r["alias_of"]]
        if len(roots) <= 1 and linked:
            continue
        if any(r["provenance"].startswith("reviewed:") for r in group):
            problems.append("unlinked identical recipes: " + ", ".join(r["id"] for r in group))
        else:
            drafts += 1
    return problems, drafts


# -------------------------------------------------------------------- main


def sha1_file(path):
    digest = hashlib.sha1()
    with open(path, "rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def generate(args):
    check_rev(args.softlist_rev, "softlist")
    inputs = []
    soft = read_softlist(args.softlist, args.softlist_rev)
    inputs.append(("mame-softlist", args.softlist_rev, sha1_file(args.softlist),
                   "software list neogeo"))
    all_sets = list(soft)
    if args.arcade:
        check_rev(args.arcade_rev, "arcade")
        arcade, build = read_arcade(args.arcade, args.arcade_rev)
        all_sets.extend(arcade)
        inputs.append(("mame-arcade", args.arcade_rev, sha1_file(args.arcade),
                       "arcade list, " + clean_text(build)))
    review = Review.parse(args.review)
    recipes = build_recipes(soft, review)
    for recipe in recipes:
        validate_recipe(recipe)
    problems, drafts = check_duplicates(recipes)
    if problems:
        raise CatalogueError("\n".join(problems))
    if drafts:
        print(f"note: {drafts} group(s) of draft recipes have identical bytes; "
              "link them with alias_of when they are reviewed", file=sys.stderr)
    return {
        "inventory.tsv": inventory_text(inputs, all_sets),
        "recipes.tsv": recipes_text(inputs, recipes, soft, review),
    }


def check_rev(rev, what):
    if not rev or not HEX_SHA1.match(rev):
        raise CatalogueError(f"--{what}-rev must be a 40-hex commit")


def command_generate(args):
    files = generate(args)
    out = Path(args.out_dir)
    out.mkdir(parents=True, exist_ok=True)
    for name, text in files.items():
        (out / name).write_text(text, encoding="utf-8", newline="\n")
    return 0


def command_check(args):
    files = generate(args)
    out = Path(args.out_dir)
    bad = []
    for name, text in files.items():
        target = out / name
        if not target.is_file() or target.read_text(encoding="utf-8") != text:
            bad.append(name)
    if bad:
        print("out of date: " + ", ".join(bad), file=sys.stderr)
        return 1
    return 0


def repo_root():
    return Path(__file__).resolve().parent.parent


def command_fbneo(args):
    out = Path(args.out).resolve()
    root = repo_root().resolve()
    if out == root or root in out.parents:
        raise CatalogueError("FBNeo rows are never committed: write them outside the repository")
    committed = read_inventory_hashes(args.inventory)
    tree = ET.parse(args.dat).getroot()
    if tree.tag != "datafile":
        raise CatalogueError(f"{args.dat}: not a DAT file")
    rows = []
    for game in tree.findall("game"):
        name = game.get("name", "")
        if not RECIPE_ID.match(name):
            raise CatalogueError(f"DAT: unusable set name {name!r}")
        members = []
        for rom in game.findall("rom"):
            status = rom.get("status")
            members.append((
                rom.get("name", ""), parse_int(rom.get("size", "0"), name),
                hex_field(rom.get("crc"), HEX_CRC, name),
                hex_field(rom.get("sha1"), HEX_SHA1, name),
                {"baddump": "bad-dump", "nodump": "no-dump"}.get(status, "")))
        rows.append((name, game.get("cloneof", ""), game.get("romof", ""),
                     clean_text(game.findtext("description")),
                     clean_text(game.findtext("year")),
                     clean_text(game.findtext("manufacturer")), members))
    rows.sort(key=lambda r: r[0])
    bios_sets = {r[0] for r in rows if r[0] == "neogeo"}
    lines = ["# Local FBNeo inventory. Never commit this file (catalogue.rs quirk 8).",
             f"# input\tfbneo\tsha1:{sha1_file(args.dat)}",
             "# S: source, set, parent, bios_parent, title, year, manufacturer, fbneo-only",
             "# M: name, size, crc32, sha1, flags"]
    for name, parent, romof, title, year, maker, members in rows:
        bios = romof if romof in bios_sets else ""
        own = [m for m in members if not (bios and m[3] in committed.get("bios", set()))]
        known = all((m[3] in committed["all"]) or (not m[3] and m[2] in committed["crc"])
                    or m[4] == "no-dump" for m in own)
        only = "fbneo-only" if not known or not own else ""
        lines.append("\t".join(["S", "fbneo", name, parent, bios, title, year, maker, only]))
        for member in sorted(members, key=lambda m: (m[0], m[3])):
            lines.append("\t".join(["M", member[0], str(member[1]), member[2], member[3], member[4]]))
    out.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    return 0


def read_inventory_hashes(path):
    """SHA-1 and CRC32 of every committed member, and of the BIOS rows."""
    found = {"all": set(), "crc": set(), "bios": set()}
    for line in Path(path).read_text(encoding="utf-8").splitlines():
        if not line.startswith("M\t"):
            continue
        fields = line.split("\t")
        if fields[4]:
            found["all"].add(fields[4])
        if fields[3]:
            found["crc"].add(fields[3])
        if fields[5].startswith("BIOS-") and fields[4]:
            found["bios"].add(fields[4])
    return found


def build_parser():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = parser.add_subparsers(dest="command", required=True)
    for name, handler in (("generate", command_generate), ("check", command_check)):
        p = sub.add_parser(name)
        p.add_argument("--softlist", required=True)
        p.add_argument("--softlist-rev", required=True)
        p.add_argument("--arcade")
        p.add_argument("--arcade-rev")
        p.add_argument("--review", required=True)
        p.add_argument("--out-dir", required=True)
        p.set_defaults(func=handler)
    p = sub.add_parser("fbneo")
    p.add_argument("--dat", required=True)
    p.add_argument("--inventory", required=True)
    p.add_argument("--out", required=True)
    p.set_defaults(func=command_fbneo)
    return parser


def main(argv=None):
    args = build_parser().parse_args(argv)
    try:
        return args.func(args)
    except CatalogueError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
