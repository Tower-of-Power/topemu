# SPDX-License-Identifier: MPL-2.0
"""Read ADR-0085 interchange files and plan their import into a disassembler.

Shared by ghidra_import.py and ida_import.py. Nothing here touches a host API.
`load` accepts one full file or every page of one selection, checks it against
the schemas in docs/tools and the ADR's relational rules, and refuses anything
else. `plan` turns it into host operations at explicitly bound addresses.
`apply` checks every address before the first write.

Keep this directory free of __init__.py: it is named `re`, and a package here
could shadow the standard library module for scripts in tools/.
"""

import argparse
import json
import re
from collections import Counter
from dataclasses import dataclass, field
from pathlib import Path
from typing import NamedTuple

U64_MAX = (1 << 64) - 1
SCHEMAS = Path(__file__).resolve().parents[2] / "docs" / "tools"
FILES = {
    "topemu.cdl/2": ("cdl-v2.schema.json", "ranges"),
    "topemu.disassembly/2": ("disassembly-v2.schema.json", "regions"),
}
# What each evidence value lets a reader claim. Inferred tags keep their exact
# source so a candidate never reads like a followed path.
TAGS = {
    "observed": "observed",
    "static_reachable": "inferred/static_reachable",
    "table_candidate": "inferred/table_candidate",
    "callback_candidate": "inferred/callback_candidate",
    "user": "user",
    "unknown": "unknown",
}
# Hosts cannot mark a native reference as a guess, so only these become one.
ASSERTED = ("observed", "user")
FLOW = ("branch", "call", "return", "fallthrough")
# Hosts derive these from the instruction. A native copy would override flow.
NOTE_ONLY = ("return", "fallthrough")


class Refused(Exception):
    """The input or the requested import is not acceptable. Nothing was written."""


# --- Reading -----------------------------------------------------------------


def _object(pairs):
    fields = dict(pairs)
    if len(fields) != len(pairs):
        raise Refused("duplicate JSON member")
    return fields


def _not_integer(text):
    raise Refused(f"JSON number {text} is not an integer")


def parse(data):
    """Decode one UTF-8 JSON document without the leniency of json.loads."""
    try:
        return json.loads(
            data.decode("utf-8"),
            object_pairs_hook=_object,
            parse_float=_not_integer,
            parse_constant=_not_integer,
        )
    except (ValueError, RecursionError) as error:
        raise Refused(f"malformed JSON: {error}") from error


# The keywords `_shape` enforces, then those that constrain nothing.
KEYWORDS = {
    *("$ref", "const", "enum", "type", "required", "dependentRequired"),
    *("properties", "additionalProperties", "items", "maxItems"),
    *("minimum", "maximum", "minLength", "maxLength", "pattern"),
    *("$schema", "$id", "$defs", "title", "description"),
}
# The only conditional rule. `Document.check_header` enforces it.
ISA_RULE = {
    "if": {"properties": {"kind": {"const": "cpu"}}},
    "then": {"required": ["isa"]},
    "else": {"not": {"required": ["isa"]}},
}


def _check_rule(rule, path):
    """Refuse a schema that says more than this reader enforces."""
    conditional = {key: rule[key] for key in ("if", "then", "else") if key in rule}
    unknown = rule.keys() - KEYWORDS - conditional.keys()
    if (
        unknown
        or conditional not in ({}, ISA_RULE)
        or rule.get("type") == "object"
        and rule.get("additionalProperties") is not False
    ):
        raise Refused(f"{path}: unsupported schema rule {sorted(unknown)}")
    for group in ("$defs", "properties"):
        for name, child in rule.get(group, {}).items():
            _check_rule(child, f"{path}/{group}/{name}")
    if "items" in rule:
        _check_rule(rule["items"], f"{path}/items")


def _schemas():
    schemas = {}
    for name, _ in FILES.values():
        schemas[name] = json.loads((SCHEMAS / name).read_text(encoding="utf-8"))
        _check_rule(schemas[name], name)
    return schemas


def _shape(schemas, file, rule, value, path):
    def fail(why):
        raise Refused(f"{path}: {why}")

    if "$ref" in rule:
        target, pointer = rule["$ref"].split("#")
        file = target or file
        found = schemas[file]
        for part in pointer.strip("/").split("/"):
            found = found[part]
        _shape(schemas, file, found, value, path)
        # The schema leaves the u64 bound of decimal strings to the reader.
        if pointer.endswith("decimal") and int(value) > U64_MAX:
            fail("exceeds u64")
        return
    if "const" in rule and value != rule["const"]:
        fail(f"expected {rule['const']!r}")
    if "enum" in rule and value not in rule["enum"]:
        fail(f"unsupported value {value!r}")
    kind = rule.get("type")
    if kind == "object":
        if not isinstance(value, dict):
            fail("expected an object")
        for key in rule.get("required", ()):
            if key not in value:
                fail(f"missing {key}")
        for key, needs in rule.get("dependentRequired", {}).items():
            if key in value and any(need not in value for need in needs):
                fail(f"{key} requires {' and '.join(needs)}")
        for key, item in value.items():
            if key not in rule["properties"]:
                fail(f"unknown member {key!r}")
            _shape(schemas, file, rule["properties"][key], item, f"{path}.{key}")
    elif kind == "array":
        if not isinstance(value, list):
            fail("expected an array")
        if len(value) > rule.get("maxItems", len(value)):
            fail("too many items")
        for index, item in enumerate(value):
            _shape(schemas, file, rule["items"], item, f"{path}[{index}]")
    elif kind == "integer":
        if (
            type(value) is not int
            or value < rule.get("minimum", value)
            or value > rule.get("maximum", value)
        ):
            fail("expected an integer in range")
    elif kind == "boolean":
        if type(value) is not bool:
            fail("expected a boolean")
    elif kind == "string":
        if not isinstance(value, str):
            fail("expected a string")
        try:
            size = len(value.encode("utf-8"))
        except UnicodeEncodeError:
            fail("unpaired surrogate")
        if size < rule.get("minLength", 0) or size > rule.get("maxLength", size):
            fail("bad length in UTF-8 bytes")
        if "pattern" in rule and not re.fullmatch(rule["pattern"], value):
            fail("bad format")


def _ascending(rows, key, what):
    keys = [key(row) for row in rows]
    if any(a >= b for a, b in zip(keys, keys[1:])):
        raise Refused(f"{what} are duplicated or out of order")


def _plane(row):
    return row["producer"], row["store"]


def _image(row):
    return row["store"], int(row["generation"])


def _optional(value):
    """Missing optional keys sort first."""
    return (0,) if value is None else (1, value)


def _row_key(row):
    at = row["location"]
    alias = at.get("logical")
    return (
        _plane(at),
        int(at["generation"]),
        int(at["start"]),
        int(at["end"]),
        _optional(
            alias
            and (int(alias["mapping_revision"]), int(alias["index"]), alias["lane"])
        ),
        row["kind"],
        row["evidence"],
        _optional(row.get("label")),
        _optional(row.get("text")),
    )


def _xref_key(row):
    ends = int(row["from"]["region"]), int(row["to"]["region"])
    return (*ends, row["kind"], row["evidence"])


class Document:
    """One complete, validated selection with all of its pages joined."""

    def __init__(self, first):
        self.schema = first["schema"]
        self.section = FILES[self.schema][1]
        self.snapshot = first["snapshot"]
        self.analysis_revision = first.get("analysis_revision")
        self.filter = first["filter"]
        self.losses = first["losses"]
        self.rows = []
        self.xrefs = []
        self.producers = {p["id"]: p for p in self.snapshot["producers"]}
        self.stores = {s["id"]: s for s in self.snapshot["stores"]}
        self.planes = {_plane(p) for p in self.snapshot["planes"]}
        self.images = {_image(i) for i in self.snapshot["selected"]}
        self.regions = {}

    def check_header(self):
        header = self.snapshot
        _ascending(header["producers"], lambda p: p["id"], "producers")
        _ascending(header["stores"], lambda s: s["id"], "stores")
        _ascending(header["planes"], _plane, "planes")
        _ascending(header["selected"], _image, "selected images")
        for losses in (header["losses"], self.losses):
            _ascending(losses, lambda x: (x["reason"], x["unit"]), "losses")
        if any((p["kind"] == "cpu") != ("isa" in p) for p in header["producers"]):
            raise Refused("exactly the CPUs need an ISA")
        for producer, store in self.planes:
            if producer not in self.producers or store not in self.stores:
                raise Refused("plane names an unknown producer or store")
        if any(store not in self.stores for store, _ in self.images):
            raise Refused("selected image names an unknown store")
        if header["complete"] != (not header["losses"]):
            raise Refused("complete contradicts the snapshot losses")
        self._check_place(self.filter, "filter")

    def _check_place(self, at, what):
        """Check whichever of the location members are present."""
        if "producer" in at and at["producer"] not in self.producers:
            raise Refused(f"{what} names an unknown producer")
        if "store" not in at:
            return
        if at["store"] not in self.stores:
            raise Refused(f"{what} names an unknown store")
        if "producer" in at and _plane(at) not in self.planes:
            raise Refused(f"{what} names an unsupported plane")
        if "generation" in at and _image(at) not in self.images:
            raise Refused(f"{what} names an unselected generation")
        if "start" in at:
            size = int(self.stores[at["store"]]["byte_len"])
            if not int(at["start"]) < int(at["end"]) <= size:
                raise Refused(f"{what} has a bad byte interval")

    def _check_claim(self, row, what):
        if self.filter.get("evidence", row["evidence"]) != row["evidence"]:
            raise Refused(f"{what} does not match the filter")
        if "hits" in row and row["evidence"] != "observed":
            raise Refused(f"{what} counts hits without observed evidence")

    def check_rows(self):
        for index, row in enumerate(self.rows):
            what, at = f"{self.section}[{index}]", row["location"]
            self._check_claim(row, what)
            self._check_place(at, what)
            unit = self.producers[at["producer"]]["bytes_per_unit"]
            if "logical" in at and at["logical"]["lane"] >= unit:
                raise Refused(f"{what} has a lane outside its unit")
            chosen = self.filter
            if any(
                chosen.get(key, at[key]) != at[key]
                for key in ("producer", "store", "generation")
            ) or (
                "start" in chosen
                and not (
                    int(at["start"]) < int(chosen["end"])
                    and int(chosen["start"]) < int(at["end"])
                )
            ):
                raise Refused(f"{what} does not match the filter")
        _ascending(self.rows, _row_key, self.section)
        if self.section != "regions":
            return
        ids = [int(row["id"]) for row in self.rows]
        _ascending(ids, int, "region IDs")
        if not self.filter and ids != list(range(len(ids))):
            raise Refused("unfiltered region IDs must count from zero")
        self.regions = dict(zip(ids, self.rows))
        for index, xref in enumerate(self.xrefs):
            what = f"xrefs[{index}]"
            self._check_claim(xref, what)
            for name in ("from", "to"):
                end = xref[name]
                region = self.regions.get(int(end["region"]))
                if region is None:
                    raise Refused(f"{what}.{name} names a missing region")
                if region["location"]["generation"] != end["generation"]:
                    raise Refused(f"{what}.{name} names another generation")
        _ascending(self.xrefs, _xref_key, "xrefs")


def load(pages):
    """Validate decoded pages, in page order, and join them into a Document."""
    if not pages:
        raise Refused("no input")
    schemas = _schemas()
    document = None
    offset = 0
    for index, page in enumerate(pages):
        name = page.get("schema") if isinstance(page, dict) else None
        if not isinstance(name, str) or name not in FILES:
            raise Refused(f"unsupported schema {name!r}, expected {' or '.join(FILES)}")
        file, section = FILES[name]
        _shape(schemas, file, schemas[file], page, f"page {index}")
        if document is None:
            document = Document(page)
            document.check_header()
        elif any(
            page.get(key) != pages[0].get(key)
            for key in ("schema", "snapshot", "analysis_revision", "filter", "losses")
        ):
            raise Refused(f"page {index} belongs to another selection")
        if page["page"]["total"] != pages[0]["page"]["total"]:
            raise Refused(f"page {index} belongs to another selection")
        if int(page["page"]["offset"]) != offset:
            raise Refused(f"page {index} does not start at row {offset}")
        if page[section] and document.xrefs:
            raise Refused("regions follow xrefs")
        document.rows += page[section]
        document.xrefs += page.get("xrefs", [])
        count = len(page[section]) + len(page.get("xrefs", []))
        offset += count
        last = index + 1 == len(pages)
        following = page["page"].get("next")
        if last and (following is not None or offset != int(page["page"]["total"])):
            raise Refused("incomplete result, pass every page")
        if not last and (following != str(offset) or not count):
            raise Refused(f"page {index} does not continue")
    document.check_rows()
    return document


def load_files(paths):
    pages = []
    for path in paths:
        try:
            pages.append(parse(Path(path).read_bytes()))
        except OSError as error:
            raise Refused(f"cannot read {path}: {error}") from error
    return load(pages)


# --- Planning ----------------------------------------------------------------


class Address(NamedTuple):
    """A host byte address. An empty space is the host's default."""

    space: str
    offset: int

    def __str__(self):
        return f"{self.space + ':' if self.space else ''}{self.offset:#x}"


_BINDING = re.compile(
    r"(?P<store>[0-9]+)(?:@(?P<generation>[0-9]+))?="
    r"(?:(?P<space>[^:=]+):)?(?P<base>0[xX][0-9a-fA-F]+|[0-9]+)"
)


def bind(document, texts):
    """Resolve STORE[@GENERATION]=[SPACE:]BASE against the selected images."""
    bases = {}
    for text in texts:
        match = _BINDING.fullmatch(text.strip())
        if not match:
            raise Refused(f"bad map {text!r}, use STORE[@GENERATION]=[SPACE:]BASE")
        store, generation = int(match["store"]), match["generation"]
        images = [
            image
            for image in sorted(document.images)
            if image[0] == store and generation in (None, str(image[1]))
        ]
        if not images:
            raise Refused(f"map {text!r} names no selected image")
        if len(images) > 1:
            raise Refused(f"map {text!r} is ambiguous, name one generation")
        if images[0] in bases:
            raise Refused(f"map {text!r} repeats an image")
        literal = match["base"]
        base = int(literal, 16 if literal[:2] in ("0x", "0X") else 10)
        bases[images[0]] = Address(match["space"] or "", base)
    if not bases:
        raise Refused("at least one map is required")
    spans = sorted(
        (base.space, base.offset, base.offset + int(document.stores[store]["byte_len"]))
        for (store, _), base in bases.items()
    )
    if any(end > U64_MAX + 1 for _, _, end in spans):
        raise Refused("a mapped image exceeds the 64-bit address space")
    if any(a[0] == b[0] and b[1] < a[2] for a, b in zip(spans, spans[1:])):
        raise Refused("mapped images overlap")
    return bases


@dataclass
class Plan:
    schema: str
    instructions: list = field(default_factory=list)
    labels: list = field(default_factory=list)
    references: list = field(default_factory=list)
    # Address -> evidence -> note lines. Every bound claim appears here.
    notes: dict = field(default_factory=dict)
    unbound: Counter = field(default_factory=Counter)

    def addresses(self):
        found = {*self.instructions, *self.notes, *(at for at, _ in self.labels)}
        for source, target, _, _ in self.references:
            found |= {source, target}
        return sorted(found)

    def note(self, address, evidence, line):
        self.notes.setdefault(address, {}).setdefault(evidence, []).append(line)


def _describe(document, at):
    producer = document.producers[at["producer"]]["name"]
    store = document.stores[at["store"]]["name"]
    text = (
        f"producer={at['producer']}:{json.dumps(producer)}"
        f" store={at['store']}:{json.dumps(store)} generation={at['generation']}"
        f" bytes=[{at['start']},{at['end']})"
    )
    if "logical" in at:
        alias = at["logical"]
        text += (
            f" logical={alias['index']} lane={alias['lane']}"
            f" map={alias['mapping_revision']}"
        )
    return text


def _extras(row):
    text = f" hits={row['hits']}" if "hits" in row else ""
    for key in ("label", "text"):
        if key in row:
            text += f" {key}={json.dumps(row[key])}"
    return text


def plan(document, bases, disassemble=False):
    """Plan the import. Rows on images without a base are counted, not placed."""
    result = Plan(document.schema)

    def place(at):
        base = bases.get(_image(at))
        return base and Address(base.space, base.offset + int(at["start"]))

    seeds = {}

    def seed(address, at):
        isa = document.producers[at["producer"]].get("isa")
        if disassemble and isa is not None:
            seeds.setdefault(address, set()).add(isa)

    labels = {}
    for row in document.rows:
        at = row["location"]
        address = place(at)
        if address is None:
            result.unbound[document.section] += 1
            continue
        identity = f"region={row['id']} " if "id" in row else ""
        result.note(
            address,
            row["evidence"],
            f"{TAGS[row['evidence']]} {row['kind']} {identity}"
            f"{_describe(document, at)}{_extras(row)}",
        )
        if "label" in row:
            labels[address, row["label"]] = None
        # A code region may start inside an instruction. An opcode cannot.
        if row["kind"] == "opcode":
            seed(address, at)
    references = {}
    for xref in document.xrefs:
        source, target = (
            document.regions[int(xref[end]["region"])]["location"]
            for end in ("from", "to")
        )
        start, stop = place(source), place(target)
        if start is None or stop is None:
            result.unbound["xrefs"] += 1
        if start is not None:
            result.note(
                start,
                xref["evidence"],
                f"{TAGS[xref['evidence']]} xref {xref['kind']}"
                f" from={xref['from']['region']} to={xref['to']['region']}"
                f" target={stop or 'unbound'}"
                f" {_describe(document, target)}{_extras(xref)}",
            )
        if stop is not None and xref["evidence"] == "observed" and xref["kind"] in FLOW:
            seed(stop, target)
        if start is None or stop is None:
            continue
        if xref["evidence"] in ASSERTED and xref["kind"] not in NOTE_ONLY:
            references[start, stop, xref["kind"], xref["evidence"]] = None
    if len(set().union(*seeds.values())) > 1:
        raise Refused("code for several ISAs, export one producer to disassemble")
    result.instructions = sorted(seeds)
    result.labels = sorted(labels)
    result.references = sorted(references)
    result.notes = dict(sorted(result.notes.items()))
    return result


# --- Applying ----------------------------------------------------------------

ADDED, PRESENT, REJECTED = "added", "already present", "refused by host"


def apply(work, host):
    """Write a plan through a host adapter. Return counts and host refusals.

    An adapter has `is_mapped(address)`, a `transaction()` context manager and
    `instruction`, `label`, `reference` and `note`, which return ADDED, PRESENT
    or REJECTED and never replace work that came from elsewhere.
    """
    for address in work.addresses():
        if not host.is_mapped(address):
            raise Refused(f"{address} is outside the program, check the maps")
    counts, refusals = Counter(), []

    def record(what, outcome, detail):
        counts[what, outcome] += 1
        if outcome == REJECTED:
            refusals.append(f"{what} {detail}")

    with host.transaction():
        for address in work.instructions:
            record("instruction", host.instruction(address), f"{address}")
        for address, name in work.labels:
            outcome = host.label(address, name)
            record("label", outcome, f"{address} {json.dumps(name)}")
        for source, target, kind, evidence in work.references:
            outcome = host.reference(source, target, kind, evidence)
            record("reference", outcome, f"{source} -> {target} {kind}")
        for address, groups in work.notes.items():
            record("note", host.note(address, work.schema, groups), f"{address}")
    return counts, refusals


def _losses(rows):
    return ", ".join(
        f"{x['reason']} {x['unit']} {x.get('count', '(count unknown)')}" for x in rows
    )


def report(document, work, counts, refusals):
    """Describe the import, including everything it could not carry over."""
    header = document.snapshot
    lines = [
        f"{document.schema} system {json.dumps(header['system'])}"
        f" snapshot {json.dumps(header['id'])}"
        f" cut {header['cut']['domain']}:{header['cut']['edge']}"
        f" mapping {header['mapping_revision']} symbols {header['symbol_revision']}"
        + (
            f" analysis {document.analysis_revision}"
            if document.analysis_revision is not None
            else ""
        )
    ]
    if document.filter:
        lines.append(f"filtered export: {json.dumps(document.filter, sort_keys=True)}")
    if header["losses"]:
        lines.append(f"INCOMPLETE capture: {_losses(header['losses'])}")
    if document.losses:
        lines.append(f"INCOMPLETE projection: {_losses(document.losses)}")
    lines += [f"{what} {how}: {n}" for (what, how), n in sorted(counts.items())]
    lines += [
        f"{what} not placed (image without a map): {n}"
        for what, n in sorted(work.unbound.items())
    ]
    return lines + [f"refused: {detail}" for detail in refusals]


def run(host, paths, maps, disassemble=False):
    """Import files through an adapter and return the report lines."""
    document = load_files(paths)
    work = plan(document, bind(document, maps), disassemble)
    return report(document, work, *apply(work, host))


class _Parser(argparse.ArgumentParser):
    # Leaving through sys.exit could take the host application down.
    def error(self, message):
        raise Refused(f"{message}\n{self.format_usage()}")


def arguments(argv):
    parser = _Parser(prog="topemu import", add_help=False)
    parser.add_argument("files", nargs="+", metavar="FILE")
    parser.add_argument(
        "--map",
        action="append",
        required=True,
        dest="maps",
        metavar="STORE[@GENERATION]=[SPACE:]BASE",
    )
    parser.add_argument("--disassemble", action="store_true")
    return parser.parse_args(argv)
