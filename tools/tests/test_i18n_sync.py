# SPDX-License-Identifier: MPL-2.0
"""Tests for tools/i18n/sync.py (standard library only).

Synthetic catalogue trees are built in a temporary directory; the last
class checks the real `locales/` tree. Run with:
    python3 -m unittest discover -s tools/tests -v
"""

import contextlib
import importlib.util
import io
import json
import struct
import sys
import tempfile
import unittest
from pathlib import Path

_REPO = Path(__file__).resolve().parents[2]
_SPEC = importlib.util.spec_from_file_location("i18n_sync", _REPO / "tools" / "i18n" / "sync.py")
sync = importlib.util.module_from_spec(_SPEC)
sys.modules["i18n_sync"] = sync
_SPEC.loader.exec_module(sync)

SOURCE_FTL = """\
### Demo resource comment.

# Context: A greeting. Room: ~20 characters.
demo-hello = Hello, { $name }!
# Context: How many save states.
#   $count is a whole number.
demo-count = { $count ->
        [0] No save states
        [one] One save state
       *[other] { $count } save states
    }
# Context: x
demo-console = Insert the Mega Drive cartridge
# Context: x
demo-button =
    .label = Open settings
-brand = TopEmu
# Context: x
demo-about = About { -brand }
"""

TARGET_FTL = """\
### Comentário do recurso.

# Context: x
demo-hello = Olá, { $name }!
# Context: x
demo-count = { $count ->
        [0] Nenhum estado salvo
        [one] { $count } estado salvo
       *[other] { $count } estados salvos
    }
# Context: x
demo-console = Insira o cartucho de Mega Drive
# Context: x
demo-button =
    .label = Abrir configurações
-brand = TopEmu
# Context: x
demo-about = Sobre o { -brand }
"""

GLOSSARY = """\
# Test glossary.
[dnt]
Mega Drive
TopEmu

[pt-BR]
save state = estado salvo | estados salvos
settings = configurações
cartridge = cartucho
"""


def write(root: Path, rel: str, content: str) -> Path:
    path = root / rel
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8")
    return path


def quiet(func, *args, **kwargs):
    """Call `func`, swallowing stdout and stderr; return (result, stdout)."""
    out = io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
        result = func(*args, **kwargs)
    return result, out.getvalue()


# --------------------------------------------------------------------------
# Synthetic fonts


def cmap_font(subtables):
    """A font with only a `cmap` table; `subtables` is a list of
    (platform, encoding, subtable bytes)."""
    header = struct.pack(">HH", 0, len(subtables))
    records = b""
    body = b""
    first = 4 + 8 * len(subtables)
    for platform, encoding, data in subtables:
        records += struct.pack(">HHI", platform, encoding, first + len(body))
        body += data
    cmap = header + records + body
    sfnt = struct.pack(">IHHHH", 0x00010000, 1, 16, 0, 0)
    record = struct.pack(">4sIII", b"cmap", 0, 12 + 16, len(cmap))
    return sfnt + record + cmap


def format4(segments):
    """A format 4 subtable from (start, end, delta) segments; the closing
    0xFFFF segment is added."""
    segments = list(segments) + [(0xFFFF, 0xFFFF, 1)]
    count = len(segments)
    ends = b"".join(struct.pack(">H", end) for _, end, _ in segments)
    starts = b"".join(struct.pack(">H", start) for start, _, _ in segments)
    deltas = b"".join(struct.pack(">h", delta) for _, _, delta in segments)
    ranges = b"\x00\x00" * count
    length = 14 + 8 * count + 2
    head = struct.pack(">HHHHHHH", 4, length, 0, count * 2, 0, 0, 0)
    return head + ends + b"\x00\x00" + starts + deltas + ranges


def format12(groups):
    """A format 12 subtable from (start, end, first glyph) groups."""
    head = struct.pack(">HHIII", 12, 0, 16 + 12 * len(groups), 0, len(groups))
    return head + b"".join(struct.pack(">III", *group) for group in groups)


# --------------------------------------------------------------------------
# Fixtures


class TreeCase(unittest.TestCase):
    """A temporary `locales/` tree with en-US, pt-BR and a glossary."""

    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.root = Path(self._tmp.name) / "locales"
        write(self.root, "en-US/demo.ftl", SOURCE_FTL)
        write(self.root, "glossary.txt", GLOSSARY)

    def target(self, text=TARGET_FTL, lock=True):
        write(self.root, "pt-BR/demo.ftl", text)
        if lock:
            sync.write_locks("pt-BR", self.root)

    def lint_errors(self, text):
        self.target(text)
        return sync.lint("pt-BR", self.root).errors

    def assert_error(self, text, needle):
        errors = self.lint_errors(text)
        self.assertTrue(
            any(needle in error for error in errors),
            f"no error containing {needle!r} in {errors}",
        )


# --------------------------------------------------------------------------
# Parsing


class ParseTests(unittest.TestCase):
    def setUp(self):
        self.catalogue = sync.parse_ftl(SOURCE_FTL, "demo.ftl")

    def test_entries_in_file_order(self):
        self.assertEqual(
            list(self.catalogue.entries),
            ["demo-hello", "demo-count", "demo-console", "demo-button", "-brand", "demo-about"],
        )
        self.assertEqual(self.catalogue.junk, [])
        self.assertEqual(self.catalogue.duplicates, [])

    def test_value_comment_and_line(self):
        hello = self.catalogue.entries["demo-hello"]
        self.assertEqual(hello.value, "Hello, { $name }!")
        self.assertEqual(hello.file, "demo.ftl")
        self.assertEqual(hello.line, 4)
        self.assertEqual(hello.context(), "Context: A greeting. Room: ~20 characters.")

    def test_resource_comment_is_not_attached(self):
        # The `###` comment is followed by a blank line and belongs to no entry.
        self.assertNotIn("Demo resource", self.catalogue.entries["demo-hello"].context())

    def test_multiline_comment_joins(self):
        count = self.catalogue.entries["demo-count"]
        self.assertEqual(count.context(), "Context: How many save states.   $count is a whole number.")

    def test_multiline_selector(self):
        count = self.catalogue.entries["demo-count"]
        self.assertEqual(
            count.value,
            "{ $count ->\n    [0] No save states\n    [one] One save state\n"
            "   *[other] { $count } save states\n}",
        )
        self.assertTrue(count.text.startswith("demo-count = { $count ->"))
        self.assertTrue(count.text.endswith("    }"))

    def test_attribute_only_message(self):
        button = self.catalogue.entries["demo-button"]
        self.assertIsNone(button.value)
        self.assertEqual(button.attributes, {"label": "Open settings"})
        self.assertEqual(button.patterns(), [("demo-button.label", "Open settings")])

    def test_term(self):
        brand = self.catalogue.entries["-brand"]
        self.assertTrue(brand.is_term)
        self.assertFalse(self.catalogue.entries["demo-about"].is_term)

    def test_value_and_attributes(self):
        catalogue = sync.parse_ftl("both = Value\n    .tooltip = Tip\n    .title = Title\n")
        entry = catalogue.entries["both"]
        self.assertEqual(entry.value, "Value")
        self.assertEqual(list(entry.attributes), ["tooltip", "title"])
        self.assertEqual(
            entry.patterns(),
            [("both", "Value"), ("both.tooltip", "Tip"), ("both.title", "Title")],
        )

    def test_blank_line_inside_a_value(self):
        catalogue = sync.parse_ftl("long =\n    First\n\n    Second\nnext = N\n")
        self.assertEqual(catalogue.entries["long"].value, "First\n\nSecond")
        self.assertEqual(catalogue.entries["next"].value, "N")

    def test_duplicates_and_junk(self):
        catalogue = sync.parse_ftl("a = A\nthis is not fluent\na = again\n", "x.ftl")
        self.assertEqual(catalogue.entries["a"].value, "A")
        self.assertEqual(catalogue.duplicates, [("a", "x.ftl", 3)])
        self.assertEqual(catalogue.junk, [("x.ftl", 2, "this is not fluent")])

    def test_source_hash_ignores_trailing_space_and_line_ends(self):
        self.assertEqual(sync.source_hash("a = b  \r\nc\n\n"), sync.source_hash("a = b\nc"))
        self.assertNotEqual(sync.source_hash("a = b"), sync.source_hash("a = c"))
        self.assertEqual(len(sync.source_hash("a = b")), 64)


class PatternTests(unittest.TestCase):
    TWO_SELECTORS = (
        "{ $a ->\n    [x] X\n   *[y] Y\n}. Then { $b ->\n    [one] one\n   *[other] other\n}"
    )

    def test_variables(self):
        self.assertEqual(sync.variables("{ $a } and { $b-c } { $a }"), {"a", "b-c"})

    def test_references_skip_functions(self):
        self.assertEqual(
            sync.references("{ -product-name } { other-msg.title } { NUMBER($x) } { $y }"),
            {"-product-name", "other-msg"},
        )

    def test_selectors_closing_and_opening_on_one_line(self):
        self.assertEqual(
            sync.selectors(self.TWO_SELECTORS),
            [("a", ["x", "y"], "y"), ("b", ["one", "other"], "other")],
        )

    def test_selector_without_default(self):
        self.assertEqual(sync.selectors("{ $a ->\n    [x] X\n    [y] Y\n}"), [("a", ["x", "y"], None)])

    def test_text_only_keeps_every_variant(self):
        text = sync.text_only(self.TWO_SELECTORS)
        for word in ("X", "Y", "Then", "one", "other"):
            self.assertIn(word, text)
        self.assertNotIn("->", text)
        self.assertNotIn("$", text)
        self.assertNotIn("[", text)
        self.assertEqual(sync.text_only("Hello, { $name }!"), "Hello, !")

    def test_display_length(self):
        self.assertEqual(sync.display_length("Hello, { $name }!"), 12)
        # The longest variant counts; a placeable is four characters.
        pattern = "Saved { $n ->\n    [one] one file\n   *[other] { $n } files\n}"
        self.assertEqual(sync.display_length(pattern), len("Saved ") + len(" ") + 4 + len(" files"))

    def test_is_plural(self):
        self.assertTrue(sync.is_plural(["one", "other"]))
        self.assertTrue(sync.is_plural(["0", "1", "other"]))
        self.assertFalse(sync.is_plural(["masculine", "other"]))
        self.assertFalse(sync.is_plural([]))

    def test_plural_categories(self):
        self.assertEqual(sync.plural_categories("pt-BR"), {"one", "many", "other"})
        self.assertEqual(sync.plural_categories("en-US"), {"one", "other"})
        self.assertEqual(sync.plural_categories("xx"), sync.ALL_CATEGORIES)


# --------------------------------------------------------------------------
# Glossary


class GlossaryTests(unittest.TestCase):
    def test_parse(self):
        glossary = sync.parse_glossary(GLOSSARY)
        self.assertEqual(glossary.dnt, ["Mega Drive", "TopEmu"])
        self.assertEqual(
            glossary.terms["pt-BR"],
            [
                ("save state", ["estado salvo", "estados salvos"]),
                ("settings", ["configurações"]),
                ("cartridge", ["cartucho"]),
            ],
        )

    def test_missing_file_is_empty(self):
        with tempfile.TemporaryDirectory() as tmp:
            glossary = sync.load_glossary(Path(tmp))
        self.assertEqual(glossary.dnt, [])
        self.assertEqual(glossary.terms, {})

    def test_dnt_is_case_sensitive_on_word_boundaries(self):
        self.assertTrue(sync.contains_dnt("the Mega Drive.", "Mega Drive"))
        self.assertTrue(sync.contains_dnt("Mega Drive", "Mega Drive"))
        self.assertFalse(sync.contains_dnt("Mega Drives", "Mega Drive"))
        self.assertFalse(sync.contains_dnt("the mega drive", "Mega Drive"))
        self.assertFalse(sync.contains_dnt("PSG2", "PSG"))
        self.assertTrue(sync.contains_dnt("PSG2 and PSG", "PSG"))

    def test_term_allows_plural_endings(self):
        self.assertTrue(sync.contains_term("Two Save States", "save state"))
        self.assertTrue(sync.contains_term("a save state.", "save state"))
        self.assertTrue(sync.contains_term("glitches", "glitch"))
        self.assertFalse(sync.contains_term("unsave state", "save state"))
        self.assertFalse(sync.contains_term("save stated", "save state"))

    def test_form_is_a_case_insensitive_substring(self):
        self.assertTrue(sync.contains_form("Estados Salvos", ["estado salvo", "estados salvos"]))
        self.assertFalse(sync.contains_form("salvamento", ["estado salvo"]))


# --------------------------------------------------------------------------
# Lock and status


class LockStatusTests(TreeCase):
    def test_lock_round_trip(self):
        self.target()
        locks = sync.read_locks("pt-BR", self.root)
        self.assertEqual(list(locks), ["demo.ftl"])
        lock = locks["demo.ftl"]
        source = sync.load_catalogue("en-US", self.root)
        self.assertEqual(set(lock), set(source.entries))
        for key, digest in lock.items():
            self.assertEqual(digest, source.entries[key].digest())
        text = (self.root / "pt-BR" / "demo.lock").read_text(encoding="utf-8")
        self.assertTrue(text.startswith(sync.LOCK_HEADER))
        body = [line for line in text.splitlines() if not line.startswith("#")]
        self.assertEqual(body, sorted(body))

    def test_missing_lock_reads_empty(self):
        self.target(lock=False)
        self.assertEqual(sync.read_locks("pt-BR", self.root), {})
        # Every translated id is then stale.
        self.assertEqual(len(sync.status("pt-BR", self.root).stale), 6)

    def test_clean_after_lock(self):
        self.target()
        current = sync.status("pt-BR", self.root)
        self.assertTrue(current.clean, current)

    def test_missing_stale_orphan(self):
        self.target(TARGET_FTL.replace("demo-about = Sobre o { -brand }\n", "demo-gone = Sumiu\n"))
        write(self.root, "en-US/demo.ftl", SOURCE_FTL.replace("Hello, { $name }!", "Hi, { $name }!"))
        current = sync.status("pt-BR", self.root)
        self.assertEqual(current.missing, ["demo-about"])
        self.assertEqual(current.stale, ["demo-hello"])
        self.assertEqual(current.orphan, ["demo-gone"])
        self.assertFalse(current.clean)

    def test_comment_change_does_not_stale(self):
        self.target()
        write(self.root, "en-US/demo.ftl", SOURCE_FTL.replace("A greeting.", "A warm greeting."))
        self.assertTrue(sync.status("pt-BR", self.root).clean)

    def test_target_locales(self):
        self.target()
        write(self.root, "en-XA/demo.ftl", "demo-hello = x\n")
        (self.root / "empty").mkdir()
        self.assertEqual(sync.target_locales(self.root), ["pt-BR"])


class FamilyFileTests(TreeCase):
    """A second file per locale loads, lints and locks on its own."""

    def setUp(self):
        super().setUp()
        write(self.root, "en-US/jag.ftl", "# Context: x\njag-bus = Memory bus of { -brand }\n")
        write(self.root, "pt-BR/jag.ftl", "# Context: x\njag-bus = Barramento do { -brand }\n")
        self.target()

    def test_loads_lints_and_locks(self):
        self.assertEqual(sync.load_catalogue("pt-BR", self.root).entries["jag-bus"].file, "jag.ftl")
        self.assertEqual(sync.lint("pt-BR", self.root).errors, [])
        self.assertTrue(sync.status("pt-BR", self.root).clean)
        locks = sync.read_locks("pt-BR", self.root)
        self.assertEqual(set(locks["jag.ftl"]), {"jag-bus"})
        self.assertNotIn("jag-bus", locks["demo.ftl"])

    def test_a_family_string_touches_only_family_files(self):
        def snapshot():
            return {p.relative_to(self.root).as_posix(): p.read_bytes() for p in self.root.rglob("*.*")}

        before = snapshot()
        write(self.root, "en-US/jag.ftl", "# Context: x\njag-bus = Memory bus of { -brand }\njag-new = New\n")
        write(self.root, "pt-BR/jag.ftl", "# Context: x\njag-bus = Barramento do { -brand }\njag-new = Novo\n")
        self.assertEqual(sync.status("pt-BR", self.root).stale, ["jag-new"])
        sync.write_locks("pt-BR", self.root)
        self.assertTrue(sync.status("pt-BR", self.root).clean)
        after = snapshot()
        changed = {name for name in before.keys() | after.keys() if before.get(name) != after.get(name)}
        self.assertEqual(changed, {"en-US/jag.ftl", "pt-BR/jag.ftl", "pt-BR/jag.lock"})

    def test_duplicate_across_files(self):
        write(self.root, "pt-BR/jag.ftl", "# Context: x\njag-bus = B { -brand }\ndemo-hello = Oi, { $name }\n")
        errors = sync.lint("pt-BR", self.root).errors
        self.assertTrue(any("pt-BR/jag.ftl:3: `demo-hello` is defined twice" in e for e in errors), errors)

    def test_duplicate_across_source_files(self):
        write(self.root, "en-US/zz.ftl", "jag-bus = Again\n")
        errors = sync.lint("pt-BR", self.root).errors
        self.assertTrue(any("en-US/zz.ftl:1: `jag-bus` is defined twice" in e for e in errors), errors)

    def test_a_moved_string_is_stale_until_locked(self):
        write(self.root, "en-US/demo.ftl", SOURCE_FTL.replace("demo-console = Insert the Mega Drive cartridge\n", ""))
        write(self.root, "en-US/jag.ftl", "jag-bus = Memory bus of { -brand }\ndemo-console = Insert the Mega Drive cartridge\n")
        write(self.root, "pt-BR/demo.ftl", TARGET_FTL.replace("demo-console = Insira o cartucho de Mega Drive\n", ""))
        write(self.root, "pt-BR/jag.ftl", "# Context: x\njag-bus = Barramento do { -brand }\ndemo-console = Insira o cartucho de Mega Drive\n")
        self.assertEqual(sync.status("pt-BR", self.root).stale, ["demo-console"])
        sync.write_locks("pt-BR", self.root)
        self.assertTrue(sync.status("pt-BR", self.root).clean)

    def test_leftover_lock_fails_lint_and_lock_removes_it(self):
        old = write(self.root, "pt-BR/sources.lock", sync.LOCK_HEADER)
        errors = sync.lint("pt-BR", self.root).errors
        self.assertTrue(any("pt-BR/sources.lock: no `.ftl` file" in e for e in errors), errors)
        sync.write_locks("pt-BR", self.root)
        self.assertFalse(old.exists())
        self.assertEqual(sync.lint("pt-BR", self.root).errors, [])


# --------------------------------------------------------------------------
# Lint


class LintTests(TreeCase):
    def test_good_translation_has_no_errors(self):
        self.assertEqual(self.lint_errors(TARGET_FTL), [])

    def test_variable_renamed(self):
        self.assert_error(TARGET_FTL.replace("Olá, { $name }", "Olá, { $nome }"), "variables")

    def test_dnt_dropped(self):
        self.assert_error(
            TARGET_FTL.replace("cartucho de Mega Drive", "cartucho do console"),
            "do-not-translate term 'Mega Drive'",
        )

    def test_glossary_term_missing(self):
        self.assert_error(TARGET_FTL.replace("Abrir configurações", "Abrir opções"), "'settings'")

    def test_plural_category_of_another_language(self):
        self.assert_error(TARGET_FTL.replace("[one]", "[few]"), "not categories of this language")

    def test_missing_default_variant(self):
        self.assert_error(TARGET_FTL.replace("*[other]", "[other]"), "has no default variant")

    def test_exact_number_variant_dropped(self):
        self.assert_error(
            TARGET_FTL.replace("        [0] Nenhum estado salvo\n", ""),
            "drops exact-number variants ['0']",
        )

    def test_string_selector_keys_must_match(self):
        write(
            self.root,
            "en-US/demo.ftl",
            SOURCE_FTL + "demo-kind = { $kind ->\n        [disc] Disc\n       *[cart] Cartridge\n    }\n",
        )
        self.assert_error(
            TARGET_FTL + "demo-kind = { $kind ->\n        [disco] Disco\n       *[cart] Cartucho\n    }\n",
            "selector keys",
        )

    def test_reference_to_a_missing_term(self):
        errors = self.lint_errors(TARGET_FTL.replace("-brand = TopEmu\n", ""))
        self.assertTrue(any("references `-brand`" in error for error in errors), errors)
        self.assertTrue(any("missing `-brand`" in error for error in errors), errors)

    def test_orphan_and_duplicate(self):
        errors = self.lint_errors(TARGET_FTL + "demo-extra = Extra\ndemo-hello = Oi\n")
        self.assertTrue(any("orphan `demo-extra`" in error for error in errors), errors)
        self.assertTrue(any("`demo-hello` is defined twice" in error for error in errors), errors)

    def test_message_without_context(self):
        self.target(TARGET_FTL.replace("# Context: x\ndemo-console", "# x\ndemo-console"))
        write(self.root, "en-US/demo.ftl", SOURCE_FTL.replace("# Context: x\ndemo-about", "demo-about"))
        errors = sync.lint("pt-BR", self.root).errors
        self.assertEqual(len(errors), 2, errors)
        self.assertRegex(errors[0], r"^en-US/demo.ftl:\d+: `demo-about` has no `# Context:` comment$")
        self.assertRegex(errors[1], r"^pt-BR/demo.ftl:\d+: `demo-console` has no `# Context:` comment$")

    def test_term_needs_no_context(self):
        self.assertNotIn("-brand", " ".join(self.lint_errors(TARGET_FTL)))

    def test_junk_line(self):
        self.assert_error(TARGET_FTL + "isto não é fluent\n", "unparsed line")

    def test_attribute_names_must_match(self):
        self.assert_error(TARGET_FTL.replace(".label =", ".title ="), "attributes")

    def test_value_presence_must_match(self):
        self.assert_error(
            TARGET_FTL.replace("demo-button =\n", "demo-button = Botão\n"),
            "value presence differs",
        )

    def test_entry_in_the_wrong_file(self):
        self.target(TARGET_FTL.replace("demo-hello = Olá, { $name }!\n", ""))
        write(self.root, "pt-BR/other.ftl", "demo-hello = Olá, { $name }!\n")
        sync.write_locks("pt-BR", self.root)
        errors = sync.lint("pt-BR", self.root).errors
        self.assertTrue(any("is in demo.ftl in en-US" in error for error in errors), errors)

    def test_length_over_budget_is_a_warning(self):
        self.target(TARGET_FTL.replace("Olá, { $name }!", "Olá, { $name }! Que bom ver você por aqui de novo"))
        report = sync.lint("pt-BR", self.root)
        self.assertEqual(report.errors, [])
        self.assertTrue(any("`demo-hello` is" in warning for warning in report.warnings), report.warnings)

    def test_glyph_coverage(self):
        self.target()
        font = Path(self._tmp.name) / "ascii.ttf"
        font.write_bytes(cmap_font([(3, 10, format12([(0x20, 0x7E, 1)]))]))
        errors = sync.lint("pt-BR", self.root, [font]).errors
        self.assertTrue(any("U+00E1" in error for error in errors), errors)
        self.assertTrue(any("U+00E7" in error for error in errors), errors)
        # A second font covering Latin-1 fills the gap.
        latin = Path(self._tmp.name) / "latin.ttf"
        latin.write_bytes(cmap_font([(3, 10, format12([(0xA0, 0xFF, 200)]))]))
        self.assertEqual(sync.lint("pt-BR", self.root, [font, latin]).errors, [])


# --------------------------------------------------------------------------
# Fonts


class CmapTests(unittest.TestCase):
    def test_format4(self):
        font = cmap_font([(3, 1, format4([(0x41, 0x43, -0x40), (0x30, 0x30, -0x30)]))])
        codes = sync.cmap_codepoints(font)
        self.assertEqual(codes, {0x41, 0x42, 0x43})  # U+0030 maps to glyph 0

    def test_format12(self):
        font = cmap_font([(0, 4, format12([(0x100, 0x101, 0), (0x1F600, 0x1F600, 7)]))])
        self.assertEqual(sync.cmap_codepoints(font), {0x101, 0x1F600})

    def test_union_of_unicode_subtables_only(self):
        font = cmap_font(
            [
                (1, 0, format4([(0x61, 0x61, 1)])),  # Macintosh Roman: ignored
                (3, 1, format4([(0x62, 0x62, 1)])),
                (3, 10, format12([(0x63, 0x63, 1)])),
            ]
        )
        self.assertEqual(sync.cmap_codepoints(font), {0x62, 0x63})

    def test_no_cmap(self):
        font = struct.pack(">IHHHH", 0x00010000, 0, 0, 0, 0)
        self.assertEqual(sync.cmap_codepoints(font), set())


# --------------------------------------------------------------------------
# Batches


class BatchTests(TreeCase):
    def setUp(self):
        super().setUp()
        write(self.root, "pt-BR/demo.ftl", "demo-hello = Olá, { $name }!\n")
        write(self.root, "pt-BR/demo.lock", sync.LOCK_HEADER + "demo-hello " + "0" * 64 + "\n")
        self.out = Path(self._tmp.name) / "batches"
        self.gallery = Path(self._tmp.name) / "gallery"
        write(self.gallery, "demo-01.png", "")
        write(self.gallery, "shell-01.png", "")

    def load(self, number):
        path = self.out / f"pt-BR-batch-{number:03}.json"
        return json.loads(path.read_text(encoding="utf-8"))

    def test_files_and_split(self):
        written = sync.batches("pt-BR", self.out, self.gallery, batch_size=4, root=self.root)
        self.assertEqual(
            sorted(path.name for path in written),
            [
                "pt-BR-batch-001.json",
                "pt-BR-batch-001.md",
                "pt-BR-batch-002.json",
                "pt-BR-batch-002.md",
            ],
        )
        first, second = self.load(1), self.load(2)
        ids = [item["id"] for item in first["messages"] + second["messages"]]
        self.assertEqual(
            ids, ["demo-hello", "demo-count", "demo-console", "demo-button", "-brand", "demo-about"]
        )
        self.assertEqual(first["locale"], "pt-BR")
        self.assertEqual(first["source_locale"], "en-US")
        self.assertEqual(first["do_not_translate"], ["Mega Drive", "TopEmu"])

    def test_item_fields(self):
        sync.batches("pt-BR", self.out, self.gallery, root=self.root)
        items = {item["id"]: item for item in self.load(1)["messages"]}
        hello = items["demo-hello"]
        self.assertEqual(hello["state"], "stale")
        self.assertEqual(hello["previous_translation"], "demo-hello = Olá, { $name }!")
        self.assertEqual(hello["context"], "Context: A greeting. Room: ~20 characters.")
        self.assertEqual(hello["source"], "demo-hello = Hello, { $name }!")
        self.assertEqual(hello["source_sha256"], sync.source_hash("demo-hello = Hello, { $name }!"))
        self.assertEqual(hello["budget"], {"demo-hello": 16})
        self.assertEqual(hello["gallery"], [str(self.gallery / "demo-01.png")])

        console = items["demo-console"]
        self.assertEqual(console["state"], "missing")
        self.assertNotIn("previous_translation", console)
        self.assertEqual(console["do_not_translate"], ["Mega Drive"])
        self.assertEqual(
            console["glossary"],
            [{"english": "cartridge", "use": "cartucho", "accepted": ["cartucho"]}],
        )
        self.assertEqual(console["budget"], {"demo-console": 43})

        self.assertEqual(items["demo-button"]["budget"], {"demo-button.label": 18})
        self.assertEqual(items["-brand"]["budget"], {})
        self.assertEqual(items["-brand"]["do_not_translate"], ["TopEmu"])
        self.assertEqual(items["demo-count"]["glossary"][0]["english"], "save state")

    def test_markdown(self):
        sync.batches("pt-BR", self.out, root=self.root)
        text = (self.out / "pt-BR-batch-001.md").read_text(encoding="utf-8")
        self.assertTrue(text.startswith("# pt-BR translation batch 1"))
        self.assertIn("### `demo-console` (demo.ftl, missing)", text)
        self.assertIn("Keep: Mega Drive", text)
        self.assertIn("Glossary: cartridge → cartucho", text)
        self.assertIn("Previous translation:", text)
        self.assertNotIn("Frame:", text)

    def test_nothing_to_do_writes_nothing(self):
        self.target()
        self.assertEqual(sync.batches("pt-BR", self.out, root=self.root), [])


# --------------------------------------------------------------------------
# Command line


class MainTests(TreeCase):
    def run_main(self, *argv):
        return quiet(sync.main, list(argv), self.root)

    def test_status_check(self):
        self.target(lock=False)
        code, out = self.run_main("status", "--check")
        self.assertEqual(code, 1)
        self.assertIn("pt-BR: 0 missing, 6 stale, 0 orphan", out)
        self.assertEqual(self.run_main("status")[0], 0)
        code, out = self.run_main("lock", "--locale", "pt-BR")
        self.assertEqual(code, 0)
        self.assertIn("pt-BR: locked 6 ids in 1 files", out)
        self.assertEqual(self.run_main("status", "--locale", "pt-BR", "--check")[0], 0)

    def test_lint_exit_code(self):
        self.target()
        self.assertEqual(self.run_main("lint", "--locale", "pt-BR")[0], 0)
        self.target(TARGET_FTL.replace("{ $name }", "{ $nome }"))
        code, out = self.run_main("lint")
        self.assertEqual(code, 1)
        self.assertIn("error:", out)

    def test_batches_command(self):
        self.target(lock=False)
        out_dir = Path(self._tmp.name) / "out"
        code, out = self.run_main("batches", "--locale", "pt-BR", "--out", str(out_dir))
        self.assertEqual(code, 0)
        self.assertIn("wrote 1 batches", out)
        self.assertTrue((out_dir / "pt-BR-batch-001.json").is_file())

    def test_unknown_locale(self):
        with self.assertRaises(SystemExit):
            self.run_main("status", "--locale", "xx-YY")
        with self.assertRaises(SystemExit):
            self.run_main("lint", "--locale", "en-US")


# --------------------------------------------------------------------------
# The real catalogues


class RepositoryTests(unittest.TestCase):
    def test_source_parses_cleanly(self):
        source = sync.load_catalogue(sync.SOURCE)
        self.assertGreater(len(source.entries), 1000)
        self.assertEqual(source.duplicates, [])
        self.assertEqual(source.junk, [])

    def test_every_translation_is_in_sync(self):
        tags = sync.target_locales()
        self.assertIn("pt-BR", tags)
        for tag in tags:
            with self.subTest(tag=tag):
                current = sync.status(tag)
                self.assertTrue(current.clean, (current.missing, current.stale, current.orphan))

    def test_every_translation_lints_clean_with_the_bundled_fonts(self):
        fonts_dir = _REPO / "crates" / "top-ui" / "fonts"
        fonts = [fonts_dir / "IBMPlexSans-Regular.ttf", fonts_dir / "IBMPlexSansJP-Regular.ttf"]
        for tag in sync.target_locales():
            with self.subTest(tag=tag):
                self.assertEqual(sync.lint(tag, fonts=fonts).errors, [])

    def test_glossary_covers_every_translation(self):
        glossary = sync.load_glossary()
        self.assertIn("TopEmu", glossary.dnt)
        for tag in sync.target_locales():
            with self.subTest(tag=tag):
                self.assertTrue(glossary.terms.get(tag), f"no [{tag}] glossary section")


if __name__ == "__main__":
    unittest.main()
