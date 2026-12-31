# SPDX-License-Identifier: MPL-2.0
"""Ghidra and IDA importers against synthetic ADR-0085 files and fake hosts.

The fakes model only the calls the adapters make. They do not prove behaviour
of a real Ghidra or IDA.
"""

import copy
import json
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace

RE = Path(__file__).resolve().parents[1] / "re"
sys.path.insert(0, str(RE))
try:
    import ghidra_import
    import ghidra_md as md
    import ghidra_neogeo
    import ghidra_recipe
    import ida_import
    import topemu_interchange as interchange
finally:
    sys.path.remove(str(RE))

Address = interchange.Address
Refused = interchange.Refused
WIDE = "9007199254740993"  # 2^53 + 1, lost by a double


def location(producer=7, start=0, end=None, generation="8", **logical):
    at = {
        "producer": producer,
        "store": 2,
        "generation": generation,
        "start": str(start),
        "end": str(start + 1 if end is None else end),
    }
    if logical:
        at["logical"] = logical
    return at


def snapshot():
    def cpu(number, name, space):
        return {
            "id": number,
            "name": name,
            "kind": "cpu",
            "isa": "test16",
            "space": space,
            "bytes_per_unit": 2,
        }

    return {
        "system": "test",
        "id": "run-1",
        "cut": {"domain": 0, "edge": str(interchange.U64_MAX)},
        "mapping_revision": "4",
        "symbol_revision": "12",
        "producers": [cpu(7, "left", 0), cpu(9, "right", 1)],
        "stores": [{"id": 2, "name": "shared", "byte_len": "256"}],
        "planes": [{"producer": 7, "store": 2}, {"producer": 9, "store": 2}],
        "selected": [
            {"store": 2, "generation": "8"},
            {"store": 2, "generation": "9"},
        ],
        "complete": True,
        "losses": [],
    }


def cdl():
    opcode = location(index="3", lane=1, mapping_revision="3")
    return {
        "schema": "topemu.cdl/2",
        "snapshot": snapshot(),
        "filter": {},
        "page": {"offset": "0", "total": "3"},
        "losses": [],
        "ranges": [
            {
                "location": opcode,
                "kind": "opcode",
                "evidence": "observed",
                "hits": WIDE,
            },
            {"location": location(start=1), "kind": "operand", "evidence": "observed"},
            {"location": location(9), "kind": "read", "evidence": "observed"},
        ],
    }


def xref(source, target, kind, evidence, **extra):
    def end(region):
        return {"region": str(region), "generation": "8"}

    return {
        "from": end(source),
        "to": end(target),
        "kind": kind,
        "evidence": evidence,
        **extra,
    }


def graph():
    def region(number, kind, evidence, **extra):
        return {
            "id": str(number),
            "location": location(start=number * 16),
            "kind": kind,
            "evidence": evidence,
            **extra,
        }

    doc = {
        "schema": "topemu.disassembly/2",
        "snapshot": snapshot(),
        "analysis_revision": "0",
        "filter": {},
        "losses": [],
        "regions": [
            region(0, "code", "observed", label="entry", text="4e"),
            region(1, "code", "static_reachable"),
            region(2, "table", "table_candidate"),
            region(3, "code", "callback_candidate"),
            region(4, "data", "user", label="palette"),
            region(5, "unknown", "unknown"),
        ],
        "xrefs": [
            xref(0, 1, "branch", "static_reachable"),
            xref(0, 1, "call", "observed", hits=WIDE),
            xref(0, 2, "pointer", "table_candidate"),
            xref(0, 3, "callback", "callback_candidate"),
            xref(0, 4, "read", "user"),
            xref(0, 5, "write", "unknown"),
            xref(1, 0, "return", "observed"),
        ],
    }
    doc["page"] = {"offset": "0", "total": "13"}
    return doc


def split(doc, count):
    """Cut a full graph after `count` regions."""
    first, last = copy.deepcopy(doc), copy.deepcopy(doc)
    first["regions"], first["xrefs"] = doc["regions"][:count], []
    first["page"]["next"] = last["page"]["offset"] = str(count)
    last["regions"] = doc["regions"][count:]
    return [first, last]


def planned(doc, maps=("2@8=0x1000",), **options):
    document = interchange.load([doc])
    return interchange.plan(document, interchange.bind(document, maps), **options)


# --- Fake Ghidra -------------------------------------------------------------


class OutOfBounds(Exception):
    pass


class InvalidInput(Exception):
    pass


class DuplicateName(Exception):
    pass


class FakeProgram:
    """A program and all of its managers, for spaces of `size` mapped bytes."""

    def __init__(self, size=0x2000, spaces=("ram", "bank")):
        self.size, self.spaces = size, spaces
        self.symbols, self.refs, self.bookmarks = {}, [], {}
        self.instructions, self.commands = set(), []
        self.transactions, self.writes = [], []
        self.taken = set()
        for name in (
            "AddressFactory",
            "Memory",
            "Listing",
            "SymbolTable",
            "ReferenceManager",
            "BookmarkManager",
        ):
            setattr(self, f"get{name}", lambda: self)

    def startTransaction(self, name):
        return 5

    def endTransaction(self, number, commit):
        self.transactions.append((number, commit))

    def getDefaultAddressSpace(self):
        return self.getAddressSpace(self.spaces[0])

    def getAddressSpace(self, name):
        if name not in self.spaces:
            return None

        def address(offset):
            if not -(1 << 63) <= offset < 1 << 63:
                raise OverflowError("not a Java long")
            if offset == 0xBAD:
                raise OutOfBounds
            return name, offset

        return SimpleNamespace(getAddress=address)

    def contains(self, address):
        return 0 <= address[1] < self.size

    def getInstructionAt(self, address):
        return address if address in self.instructions else None

    def getSymbols(self, address):
        return [
            SimpleNamespace(getName=lambda n=n: n)
            for n, _ in self.symbols.get(address, ())
        ]

    def createLabel(self, address, name, source):
        if " " in name:
            raise InvalidInput
        if name in self.taken:
            raise DuplicateName
        self.symbols.setdefault(address, []).append((name, source))
        self.writes.append(("label", address, name))

    def getReferencesFrom(self, start):
        return [
            SimpleNamespace(getToAddress=lambda r=r: r[1])
            for r in self.refs
            if r[0] == start
        ]

    def addMemoryReference(self, *ref):
        self.refs.append(ref)
        self.writes.append(("reference", *ref))

    def getBookmark(self, address, kind, category):
        text = self.bookmarks.get((address, kind, category))
        return text and SimpleNamespace(
            getComment=lambda: text, key=(address, kind, category)
        )

    def setBookmark(self, address, kind, category, text):
        self.bookmarks[address, kind, category] = text
        self.writes.append(("bookmark", address, category, text))

    def removeBookmark(self, bookmark):
        del self.bookmarks[bookmark.key]


class Names:
    """Stand in for a Java enumeration: every member is its own name."""

    def __getattr__(self, name):
        return name


def ghidra(program):
    class DisassembleCommand:
        def __init__(self, address, only, follow):
            self.made = address, only, follow

        def enableCodeAnalysis(self, enabled):
            self.analysis = enabled

        def applyTo(self, target):
            target.commands.append((*self.made, self.analysis))
            target.instructions.add(self.made[0])

    return ghidra_import.GhidraHost(
        program,
        SimpleNamespace(
            AddressOutOfBoundsException=OutOfBounds,
            AddressSet=lambda low, high: (low, high),
            DisassembleCommand=DisassembleCommand,
            DuplicateNameException=DuplicateName,
            InvalidInputException=InvalidInput,
            RefType=Names(),
            SourceType=Names(),
        ),
    )


# --- Fake IDA ----------------------------------------------------------------


class FakeIda:
    """Every module the adapter uses, backed by one database."""

    SN_CHECK, SN_NOWARN, XREF_USER = 0, 0x100, 0x20
    fl_CN, fl_JN, dr_O, dr_W, dr_R = 17, 19, 1, 2, 3

    def __init__(self, size=0x2000, bits=8, comment_limit=10**6):
        self.size, self.bits, self.limit = size, bits, comment_limit
        self.names, self.comments, self.flags = {}, {}, {}
        self.crefs, self.drefs = [], []
        self.ida_bytes = self.ida_name = self.ida_ua = self
        self.ida_xref = self.idautils = self

    def is_mapped(self, ea):
        return ea < self.size

    def nbits(self, ea):
        return self.bits

    def get_flags(self, ea):
        return ea, self.flags.get(ea)

    def is_code(self, flags):
        return flags[1] == "code"

    def is_unknown(self, flags):
        return flags[1] is None

    def has_user_name(self, flags):
        return flags[0] in self.names

    def create_insn(self, ea):
        self.flags[ea] = "code"
        return 2

    def get_name(self, ea):
        return self.names.get(ea, "")

    def set_name(self, ea, name, flags):
        if " " in name or name in self.names.values():
            return False
        self.names[ea] = name
        return True

    def XrefsFrom(self, ea, flags):
        return [
            SimpleNamespace(to=ref[1])
            for ref in self.crefs + self.drefs
            if ref[0] == ea
        ]

    def add_cref(self, *ref):
        self.crefs.append(ref)
        return True

    def add_dref(self, *ref):
        self.drefs.append(ref)
        return True

    def get_cmt(self, ea, repeatable):
        return self.comments.get(ea)

    def set_cmt(self, ea, text, repeatable):
        self.comments[ea] = text[: self.limit]
        return True


class Contract(unittest.TestCase):
    def refuse(self, doc, message):
        with self.assertRaisesRegex(Refused, message):
            interchange.load(doc if isinstance(doc, list) else [doc])

    def test_valid_files_keep_wide_values_exact(self):
        self.assertEqual(interchange.load([cdl()]).rows[0]["hits"], WIDE)
        document = interchange.load([graph()])
        self.assertEqual(document.xrefs[1]["hits"], WIDE)
        self.assertEqual(
            document.snapshot["cut"]["edge"], str(interchange.U64_MAX)
        )

    def test_every_evidence_value_of_the_schema_has_a_tag(self):
        schema = interchange._schemas()["cdl-v2.schema.json"]
        self.assertEqual(
            list(interchange.TAGS), schema["$defs"]["evidence"]["enum"]
        )

    def test_a_schema_rule_the_reader_does_not_enforce_is_refused(self):
        for rule in (
            {"type": "array", "items": {"type": "integer", "multipleOf": 2}},
            {"type": "object", "properties": {}},
            {"$defs": {"x": {"if": {}, "then": {}}}},
        ):
            with self.subTest(rule=rule), self.assertRaisesRegex(Refused, "schema"):
                interchange._check_rule(rule, "test")

    def test_noncanonical_decimals_are_refused(self):
        for bad in (1, True, None, "", "01", "+1", "-1", " 1", "1\n", "1.0", "1e2",
                    "١", str(1 << 64)):
            with self.subTest(bad=bad):
                doc = cdl()
                doc["snapshot"]["cut"]["edge"] = bad
                self.refuse(doc, "cut.edge")
        doc = cdl()
        doc["ranges"][0]["hits"] = "0"
        self.refuse(doc, "hits")

    def test_shapes_are_closed(self):
        for change, message in (
            (lambda d: d.update(schema="topemu.cdl/1"), "unsupported schema"),
            (lambda d: d.update(schema=[]), "unsupported schema"),
            (lambda d: d.update(extra=1), "unknown member"),
            (lambda d: d.pop("losses"), "missing losses"),
            (lambda d: d["ranges"][0].update(evidence="user"), "expected 'observed'"),
            (lambda d: d["ranges"][0].update(kind="code"), "unsupported value"),
            (lambda d: d["ranges"][0]["location"].update(store=True), "integer"),
            (lambda d: d["snapshot"].update(complete=1), "boolean"),
            (lambda d: d["snapshot"].update(id="\ud800"), "surrogate"),
            (lambda d: d["snapshot"]["producers"][0].update(name="é" * 33), "UTF-8"),
            (lambda d: d["snapshot"]["producers"][0].pop("isa"), "ISA"),
            (lambda d: d["snapshot"]["producers"][0].update(kind="dma"), "ISA"),
            (lambda d: d.update(filter={"generation": "8"}), "requires store"),
        ):
            with self.subTest(message=message):
                doc = cdl()
                change(doc)
                self.refuse(doc, message)
        self.refuse([[]], "unsupported schema")
        self.refuse([], "no input")

    def test_json_leniency_is_refused(self):
        for text in (b"{", b'{"a":1,"a":2}', b"1.0", b"NaN", b"\xff", b"[" * 10**6):
            with self.subTest(text=text[:20]), self.assertRaises(Refused):
                interchange.parse(text)

    def test_locations_resolve_against_the_dictionaries(self):
        for at, message in (
            (location(11), "unknown producer"),
            (location(generation="10"), "unselected generation"),
            (location(start=5, end=5), "interval"),
            (location(start=5, end=257), "interval"),
            (location(index="0", lane=2, mapping_revision="0"), "lane"),
        ):
            with self.subTest(message=message):
                doc = cdl()
                doc["ranges"][0]["location"] = at
                self.refuse(doc, message)
        doc = cdl()
        doc["snapshot"]["planes"].pop(0)
        self.refuse(doc, "unsupported plane")

    def test_order_is_numeric_and_strict(self):
        doc = cdl()
        doc["ranges"][0]["location"] = location(start=9)
        doc["ranges"][1]["location"] = location(start=10)
        interchange.load([doc])
        doc["ranges"][:2] = doc["ranges"][1::-1]
        self.refuse(doc, "out of order")
        doc["ranges"][1] = doc["ranges"][0]
        self.refuse(doc, "duplicated")
        doc = graph()
        doc["xrefs"].reverse()
        self.refuse(doc, "xrefs are")

    def test_graph_references_are_closed(self):
        for key, value, message in (
            ("region", "6", "missing region"),
            ("generation", "9", "another generation"),
        ):
            for end in ("from", "to"):
                doc = graph()
                doc["xrefs"][-1][end][key] = value
                self.refuse(doc, message)
        doc = graph()
        doc["xrefs"][0]["hits"] = "1"
        self.refuse(doc, "without observed evidence")
        doc = graph()
        doc["regions"][5]["id"] = "6"
        doc["xrefs"] = []
        doc["page"]["total"] = "6"
        self.refuse(doc, "count from zero")

    def test_filter_and_losses_match_the_rows(self):
        doc = cdl()
        doc["filter"] = {"producer": 7}
        self.refuse(doc, "does not match the filter")
        doc["ranges"].pop()
        doc["page"]["total"] = "2"
        interchange.load([doc])
        doc["filter"] = {"store": 2, "start": "1", "end": "2"}
        self.refuse(doc, "does not match the filter")
        doc = cdl()
        doc["snapshot"]["complete"] = False
        self.refuse(doc, "complete contradicts")

    def test_pages_join_only_when_whole_and_from_one_selection(self):
        whole = interchange.load([graph()])
        pages = split(graph(), 2)
        joined = interchange.load(pages)
        self.assertEqual((joined.rows, joined.xrefs), (whole.rows, whole.xrefs))
        self.refuse(pages[:1], "incomplete")
        self.refuse(pages[1:], "does not start")
        self.refuse(pages[::-1], "does not start")
        pages[1]["analysis_revision"] = "1"
        self.refuse(pages, "another selection")


class Planning(unittest.TestCase):
    def test_maps_name_exactly_one_image_each(self):
        document = interchange.load([cdl()])
        for maps, message in (
            ([], "at least one"),
            (["2"], "bad map"),
            (["2@8=-1"], "bad map"),
            (["2=0"], "ambiguous"),
            (["3=0"], "no selected image"),
            (["2@8=0", "2@8=512"], "repeats"),
            (["2@8=0", "2@9=255"], "overlap"),
            (["2@8=0xffffffffffffff01"], "64-bit"),
        ):
            with self.subTest(maps=maps), self.assertRaisesRegex(Refused, message):
                interchange.bind(document, maps)
        self.assertEqual(
            interchange.bind(document, ["2@8=0", "2@9=bank:0x0"]),
            {(2, 8): Address("", 0), (2, 9): Address("bank", 0)},
        )

    def test_evidence_classes_stay_apart(self):
        work = planned(graph())
        self.assertEqual(
            [next(iter(groups)) for groups in work.notes.values()],
            list(interchange.TAGS),
        )
        entry = work.notes[Address("", 0x1000)]
        self.assertEqual(len(entry), 6)
        for evidence, lines in entry.items():
            self.assertTrue(
                all(x.startswith(interchange.TAGS[evidence] + " ") for x in lines)
            )
        # Only the observed call and the user's read become native references.
        self.assertEqual(
            [(b.offset, kind, tag) for _, b, kind, tag in work.references],
            [(0x1010, "call", "observed"), (0x1040, "read", "user")],
        )

    def test_notes_keep_every_field(self):
        note = planned(cdl()).notes[Address("", 0x1000)]["observed"]
        self.assertEqual(
            note,
            [
                'observed opcode producer=7:"left" store=2:"shared" generation=8'
                f" bytes=[0,1) logical=3 lane=1 map=3 hits={WIDE}",
                'observed read producer=9:"right" store=2:"shared" generation=8'
                " bytes=[0,1)",
            ],
        )

    def test_text_cannot_forge_a_note_line(self):
        doc = graph()
        doc["regions"][0]["text"] = "x\nobserved forged"
        lines = planned(doc).notes[Address("", 0x1000)]["observed"]
        self.assertFalse(any("\n" in line for line in lines))

    def test_only_proven_instruction_starts_are_disassembled(self):
        self.assertEqual(planned(cdl()).instructions, [])
        self.assertEqual(
            planned(cdl(), disassemble=True).instructions, [Address("", 0x1000)]
        )
        # Targets of the observed call and return. Code regions alone are not.
        self.assertEqual(
            planned(graph(), disassemble=True).instructions,
            [Address("", 0x1000), Address("", 0x1010)],
        )
        doc = cdl()
        doc["snapshot"]["producers"][1]["isa"] = "other"
        doc["ranges"][2]["kind"] = "opcode"
        with self.assertRaisesRegex(Refused, "several ISAs"):
            planned(doc, disassemble=True)
        planned(doc)

    def test_unbound_images_are_counted(self):
        doc = graph()
        doc["regions"][5]["location"]["generation"] = "9"
        doc["xrefs"][5]["to"]["generation"] = "9"
        work = planned(doc)
        self.assertEqual(work.unbound, {"regions": 1, "xrefs": 1})
        self.assertIn(
            "target=unbound", work.notes[Address("", 0x1000)]["unknown"][0]
        )

    def test_the_report_names_losses_and_filters(self):
        doc = cdl()
        doc["filter"] = {"store": 2}
        doc["snapshot"]["complete"] = False
        doc["snapshot"]["losses"] = [{"reason": "overflow", "unit": "fragment"}]
        doc["losses"] = [{"reason": "budget", "unit": "range", "count": WIDE}]
        document = interchange.load([doc])
        text = "\n".join(interchange.report(document, planned(doc), {}, []))
        self.assertIn("INCOMPLETE capture: overflow fragment (count unknown)", text)
        self.assertIn(f"INCOMPLETE projection: budget range {WIDE}", text)
        self.assertIn('filtered export: {"store": 2}', text)

    def test_arguments_do_not_exit_the_host(self):
        options = interchange.arguments(["a", "b", "--map=2=0", "--map", "3=4"])
        self.assertEqual((options.files, options.maps), (["a", "b"], ["2=0", "3=4"]))
        with self.assertRaises(Refused):
            interchange.arguments(["a"])


class NeoGeoRecipes(unittest.TestCase):
    def setUp(self):
        self.language = "z80:LE:16:default"
        self.row = dict(name="M1_8000_B06", store=257, base=0x8000, offset=0x18000,
                        length=0x4000, bank="6", generation="1", overlay=True)

    def validate(self, rows):
        recipe = dict(schema="topemu.neogeo.ghidra/1", board="aes",
                      language=self.language, blocks=rows, cut="42")
        return ghidra_recipe.validate(
            json.dumps(recipe).encode(), self.language, ghidra_neogeo.FORM
        )

    def test_refuse_collisions_bad_extents_and_script_text(self):
        for rows in (
            [self.row, self.row],
            [dict(self.row, name="bad\nname")],
            [dict(self.row, name="X'); print(1)")],
            [dict(self.row, generation="01")],
            [dict(self.row, base=0xF000)],
            [dict(self.row, length=True)],
            [dict(self.row, overlay=False), dict(self.row, name="B", overlay=False)],
            [self.row] * 513,
        ):
            with self.subTest(row=rows[-1]), self.assertRaises(Refused):
                self.validate(rows)
        with self.assertRaises(Refused):
            ghidra_recipe.validate(
                b" " * (256 * 1024 + 1), self.language, ghidra_neogeo.FORM
            )

    def test_create_distinct_spaces_and_escape_guest_comments(self):
        program = FakeProgram()
        comments = {}
        program.getBlock = comments.get

        def create(name, base, size, overlay):
            self.assertEqual((base, size, overlay), (("ram", 0), 2, True))
            space = SimpleNamespace(getName=lambda: name)
            start = SimpleNamespace(getAddressSpace=lambda: space)
            return SimpleNamespace(
                getStart=lambda: start,
                setComment=lambda text: comments.update({name: text}),
            )

        program.createUninitializedBlock = create
        label = 'A"\\\n\x00.S'
        rows = [dict(name=f"CD_8_S1_G{i}", store=8, base=0, length=2, offset=0,
                     generation=str(i), segment="1", overlay=True, request_label=label)
                for i in (1, 2)]
        ghidra_recipe.create(ghidra(program), self.validate(rows)["blocks"])
        self.assertEqual(program.transactions, [(5, True)])
        self.assertEqual(len(comments), 2)
        for text in comments.values():
            self.assertNotIn("\n", text)
            self.assertNotIn("\x00", text)
            self.assertEqual(json.loads(text.removeprefix("TopEmu "))["request_label"], label)
        with self.assertRaises(Refused):
            ghidra_recipe.create(ghidra(program), rows)
        self.assertEqual(program.transactions[-1], (5, False))

    def test_filtered_v2_rows_use_the_block_origin_even_above_64k(self):
        page = cdl()
        page["snapshot"]["stores"][0]["byte_len"] = str(0x40000)
        for item in page["ranges"]:
            at = item["location"]
            for key in ("start", "end"):
                at[key] = str(int(at[key]) + 0x18000)
        document = interchange.load([page])
        row = dict(self.row, store=2, generation="8")
        recipe = self.validate([row])
        with self.assertRaisesRegex(Refused, "different cuts"):
            ghidra_recipe.bind_block(document, recipe, row)
        recipe["cut"] = page["snapshot"]["cut"]["edge"]
        work = interchange.plan(document, ghidra_recipe.bind_block(document, recipe, row))
        self.assertEqual(set(work.notes), {Address(row["name"], 0x8000),
                                           Address(row["name"], 0x8001)})
        with self.assertRaises(Refused):
            ghidra_recipe.bind_block(document, recipe, dict(row, length=1))
        with self.assertRaises(Refused):
            ghidra_recipe.bind_block(document, recipe, dict(row, generation="7"))


class MegaDriveRecipes(unittest.TestCase):
    LANGUAGE = "68000:BE:32:default"

    def recipe(self, **fields):
        rows = [
            dict(name="ROM_000000", store=1, base=0, offset=0, length=0x1000,
                 overlay=False, access="r-x", generation="0"),
            dict(name="ROM_000000_B01", store=1, base=0, offset=0x1000, length=0x1000,
                 overlay=True, access="r-x", bank="1"),
            dict(name="WORD_RAM_001000_1M0", store=6, base=0x1000, offset=0, length=0x100,
                 overlay=True, access="rwx", linear=False, generation="8"),
        ]
        recipe = dict(schema="topemu.md.ghidra/1", board="mcd", language=self.LANGUAGE,
                      cut="42", evidence=dict(cut="42"), blocks=rows,
                      marks=dict(names=[], code=[], data=[]))
        return {**recipe, **fields}

    def validate(self, recipe):
        return ghidra_recipe.validate(json.dumps(recipe).encode(), self.LANGUAGE, md.FORM)

    def program(self):
        return FakeProgram(spaces=("ram", "ROM_000000_B01", "WORD_RAM_001000_1M0"))

    def test_refuse_unknown_fields_access_and_linear_values(self):
        self.validate(self.recipe())
        for change in (dict(access="rwz"), dict(access=7), dict(linear=True),
                       dict(linear=0), dict(bank="-1"), dict(request_label="x"),
                       dict(length=(1 << 24) + 1)):
            recipe = self.recipe()
            recipe["blocks"][0].update(change)
            with self.subTest(change=change), self.assertRaises(Refused):
                self.validate(recipe)
        for change in (dict(board="aes"), dict(evidence=dict(cut="x")), dict(cut=42)):
            with self.subTest(change=change), self.assertRaises(Refused):
                self.validate(self.recipe(**change))

    def test_create_sets_permissions(self):
        program = FakeProgram()
        made = {}
        program.getBlock = made.get

        def create(name, base, size, overlay):
            space = SimpleNamespace(getName=lambda: name)
            block = made[name] = SimpleNamespace(
                getStart=lambda: SimpleNamespace(getAddressSpace=lambda: space))
            for key in ("Read", "Write", "Execute", "Comment"):
                setattr(block, f"set{key}", lambda v, key=key: setattr(block, key, v))
            return block

        program.createUninitializedBlock = create
        ghidra_recipe.create(ghidra(program), self.validate(self.recipe())["blocks"])
        self.assertEqual(program.transactions, [(5, True)])
        self.assertEqual(
            {name: (b.Read, b.Write, b.Execute) for name, b in made.items()},
            {"ROM_000000": (True, False, True), "ROM_000000_B01": (True, False, True),
             "WORD_RAM_001000_1M0": (True, True, True)},
        )

    def test_marks_go_to_their_block_and_repeat_without_change(self):
        hostile = 'x"); evil(\n'
        recipe = self.validate(self.recipe(marks=dict(
            names=[[0, 0x10, "Start"], [1, 0x10, "Banked"], [2, 0x1002, "bad name"],
                   [0, 0x20, hostile]],
            code=[[0, 0x10], [1, 0x10]],
            data=[[0, 0x20, 4]],
        )))
        program = self.program()
        host = ghidra(program)
        md.apply_marks(host, recipe)
        self.assertEqual(program.transactions, [(5, True)])
        self.assertEqual(program.symbols, {
            ("ram", 0x10): [("Start", "IMPORTED")],
            ("ROM_000000_B01", 0x10): [("Banked", "IMPORTED")],
        })
        self.assertEqual(program.instructions,
                         {("ram", 0x10), ("ROM_000000_B01", 0x10)})
        notes = {(key[0], key[2]): text for key, text in program.bookmarks.items()}
        self.assertEqual(notes[("ram", 0x20), f"{md.SCHEMA} observed"], "data length=4")
        self.assertEqual(notes[("ram", 0x20), f"{md.SCHEMA} user"],
                         f"label={json.dumps(hostile)}")
        self.assertEqual(notes[("WORD_RAM_001000_1M0", 0x1002), f"{md.SCHEMA} user"],
                         'label="bad name"')
        before = len(program.writes)
        md.apply_marks(host, recipe)
        self.assertEqual(len(program.writes), before)

    def test_bad_marks_change_nothing(self):
        for marks in (
            None,
            dict(names=[], code=[]),
            dict(names=[], code=[[0, 0x1000]], data=[]),
            dict(names=[], code=[[3, 0]], data=[]),
            dict(names=[], code=[[-1, 0]], data=[]),
            dict(names=[], code=[[0, True]], data=[]),
            dict(names=[], code=[[0, 1], [0, 1]], data=[]),
            dict(names=[], code=[], data=[[0, 0xFFF, 2]]),
            dict(names=[], code=[], data=[[0, 0, 0]]),
            dict(names=[[0, 0, ""]], code=[], data=[]),
            dict(names=[[0, 0, "a" * 257]], code=[], data=[]),
            dict(names=[[0, 0, 7]], code=[], data=[]),
        ):
            program = self.program()
            with self.subTest(marks=marks), self.assertRaises(Refused):
                md.apply_marks(ghidra(program), self.recipe(marks=marks))
            self.assertEqual((program.writes, program.transactions), ([], []))
        program = FakeProgram(size=0x10)
        marks = dict(names=[[0, 0x10, "Start"]], code=[], data=[])
        with self.assertRaisesRegex(Refused, "Create the blocks first"):
            md.apply_marks(ghidra(program), self.recipe(marks=marks))
        self.assertEqual(program.writes, [])

    def test_v2_evidence_needs_its_cut_and_a_linear_block(self):
        page = cdl()
        document = interchange.load([page])
        recipe = self.recipe(evidence=dict(cut=page["snapshot"]["cut"]["edge"]))
        row = dict(recipe["blocks"][0], store=2, generation="8")
        length = int(page["snapshot"]["stores"][0]["byte_len"])
        row["length"] = min(0x1000, length)
        bound = ghidra_recipe.bind_block(document, recipe, row)
        self.assertEqual(bound, {(2, 8): Address("", 0)})
        with self.assertRaisesRegex(Refused, "not consecutive"):
            ghidra_recipe.bind_block(document, recipe, dict(row, linear=False))
        with self.assertRaisesRegex(Refused, "different cuts"):
            ghidra_recipe.bind_block(document, self.recipe(), row)


class Hosts(unittest.TestCase):
    def run_import(self, host, doc, maps=("2@8=0x1000",), **options):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "export.json"
            path.write_text(json.dumps(doc), encoding="utf-8")
            return interchange.run(host, [path], maps, **options)

    def test_ghidra_import(self):
        program = FakeProgram()
        lines = self.run_import(ghidra(program), graph(), disassemble=True)
        self.assertEqual(program.transactions, [(5, True)])
        self.assertEqual(program.symbols[("ram", 0x1000)], [("entry", "IMPORTED")])
        self.assertEqual(
            program.refs,
            [
                (("ram", 0x1000), ("ram", 0x1010), "UNCONDITIONAL_CALL", "IMPORTED", -1),
                (("ram", 0x1000), ("ram", 0x1040), "READ", "USER_DEFINED", -1),
            ],
        )
        for address, only, follow, analysis in program.commands:
            self.assertEqual((only, follow, analysis), ((address,) * 2, False, False))
        self.assertIn(
            (("ram", 0x1050), "Analysis", "topemu.disassembly/2 unknown"),
            program.bookmarks,
        )
        self.assertIn("label added: 2", lines)

    def test_ghidra_spaces_and_high_addresses(self):
        program = FakeProgram()
        self.run_import(ghidra(program), cdl(), ["2@8=bank:0x10"])
        self.assertEqual({key[0][0] for key in program.bookmarks}, {"bank"})
        host = ghidra(program)
        self.assertEqual(host._address(Address("", interchange.U64_MAX)), ("ram", -1))
        self.assertFalse(host.is_mapped(Address("", 0xBAD)))
        with self.assertRaisesRegex(Refused, "no address space"):
            self.run_import(host, cdl(), ["2@8=nowhere:0"])

    def test_ghidra_reports_a_duplicate_label_and_continues(self):
        program = FakeProgram()
        program.taken.add("entry")
        lines = self.run_import(ghidra(program), graph())
        self.assertIn('refused: label 0x1000 "entry"', lines)
        self.assertIn("label refused by host: 1", lines)
        self.assertEqual(program.transactions, [(5, True)])
        self.assertEqual(
            program.symbols, {("ram", 0x1040): [("palette", "IMPORTED")]}
        )
        key = ("ram", 0x1000), "Analysis", "topemu.disassembly/2 observed"
        self.assertIn('label="entry"', program.bookmarks[key])

    def test_ghidra_rolls_back_on_failure(self):
        program = FakeProgram()
        program.setBookmark = None
        with self.assertRaises(TypeError):
            self.run_import(ghidra(program), cdl())
        self.assertEqual(program.transactions, [(5, False)])

    def test_ghidra_drops_a_claim_the_new_export_lacks(self):
        program = FakeProgram()
        host = ghidra(program)
        at = Address("", 0)
        host.note(at, "topemu.disassembly/2", {"user": ["user a"]})
        host.note(at, "topemu.cdl/2", {"observed": ["observed b"]})
        host.note(at, "topemu.disassembly/2", {"unknown": ["unknown c"]})
        self.assertEqual(
            sorted(key[2] for key in program.bookmarks),
            ["topemu.cdl/2 observed", "topemu.disassembly/2 unknown"],
        )

    def test_ida_import(self):
        api = FakeIda()
        self.run_import(ida_import.IdaHost(api), graph(), disassemble=True)
        self.assertEqual(api.names, {0x1000: "entry", 0x1040: "palette"})
        self.assertEqual(api.crefs, [(0x1000, 0x1010, api.fl_CN | api.XREF_USER)])
        self.assertEqual(api.drefs, [(0x1000, 0x1040, api.dr_R | api.XREF_USER)])
        self.assertEqual(api.flags, {0x1000: "code", 0x1010: "code"})
        self.assertIn(
            "topemu.disassembly/2 inferred/static_reachable code",
            api.comments[0x1010],
        )

    def test_ida_keeps_existing_work(self):
        api = FakeIda()
        api.names[0x1000] = "mine"
        api.comments[0x1000] = "first\n\nlast"
        api.flags[0x1000] = "data"
        lines = self.run_import(ida_import.IdaHost(api), graph(), disassemble=True)
        self.assertEqual(api.names[0x1000], "mine")
        self.assertEqual(api.flags[0x1000], "data")
        self.assertTrue(api.comments[0x1000].startswith("first\n\nlast\ntopemu."))
        self.assertIn('refused: label 0x1000 "entry"', lines)
        self.assertIn("refused: instruction 0x1000", lines)

    def test_ida_reports_a_shortened_comment(self):
        api = FakeIda(comment_limit=20)
        api.comments[0x1000] = "mine"
        lines = self.run_import(ida_import.IdaHost(api), cdl())
        self.assertEqual(api.comments[0x1000], "mine")
        self.assertIn("refused: note 0x1000", lines)

    def test_ida_refuses_spaces_and_wide_bytes(self):
        with self.assertRaisesRegex(Refused, "linear address"):
            self.run_import(ida_import.IdaHost(FakeIda()), cdl(), ["2@8=ram:0"])
        with self.assertRaisesRegex(Refused, "8-bit"):
            self.run_import(ida_import.IdaHost(FakeIda(bits=16)), cdl())

    def test_a_map_outside_the_program_writes_nothing(self):
        program, api = FakeProgram(size=0x1001), FakeIda(size=0x1001)
        for host in (ghidra(program), ida_import.IdaHost(api)):
            with self.assertRaisesRegex(Refused, "outside the program"):
                self.run_import(host, graph())
        self.assertEqual((program.writes, program.transactions), ([], []))
        self.assertEqual((api.names, api.comments, api.crefs), ({}, {}, []))

    def test_a_label_the_host_rejects_is_reported_and_kept_in_the_note(self):
        doc = graph()
        doc["regions"][0]["label"] = "bad name"
        program, api = FakeProgram(), FakeIda()
        for host in (ghidra(program), ida_import.IdaHost(api)):
            lines = self.run_import(host, doc)
            self.assertIn('refused: label 0x1000 "bad name"', lines)
        self.assertIn('label="bad name"', api.comments[0x1000])

    def test_repeating_an_import_changes_nothing(self):
        program, api = FakeProgram(), FakeIda()
        for host, state in (
            (ghidra(program), lambda: program.writes),
            (ida_import.IdaHost(api), lambda: (api.comments, api.names, api.crefs)),
        ):
            self.run_import(host, graph(), disassemble=True)
            before = copy.deepcopy(state())
            lines = self.run_import(host, graph(), disassemble=True)
            self.assertEqual(state(), before)
            self.assertFalse([x for x in lines if " added" in x])

    def test_writes_do_not_depend_on_member_or_map_order(self):
        def shuffled(value):
            if isinstance(value, dict):
                return {key: shuffled(value[key]) for key in reversed(value)}
            return [shuffled(x) for x in value] if isinstance(value, list) else value

        seen = []
        for doc, maps in (
            (graph(), ["2@8=0x1000", "2@9=0"]),
            (shuffled(graph()), ["2@9=0", "2@8=0x1000"]),
        ):
            program = FakeProgram()
            lines = self.run_import(ghidra(program), doc, maps)
            seen.append((program.writes, lines))
        self.assertEqual(*seen)


if __name__ == "__main__":
    unittest.main()
