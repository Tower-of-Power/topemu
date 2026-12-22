#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Translation catalogue sync for the Fluent catalogues (ADR-0023, UX-B4).

Standard library only. `en-US` is the source; every other directory under
`locales/` with `.ftl` files is a translation of it. Every `.ftl` file in a
directory belongs to the catalogue: one per surface (`shell.ftl`) and one per
system family (`jag.ftl`). Beside each translated `<name>.ftl` sits
`<name>.lock`: one line per id translated in that file with the SHA-256 of the
English entry it was translated from, so a changed source shows up as stale.

Subcommands:

    status  [--locale TAG] [--check]
        Missing (in en-US, not translated), stale (en-US changed since the
        lock) and orphan (translated, gone from en-US) ids per locale.
        `--check` exits 1 when any locale is out of sync.
    lock    [--locale TAG]
        Rewrite the lock beside each `.ftl` file with the current en-US hash
        of every id the file translates, and delete locks without an `.ftl`
        file. Run it after editing strings or merging a translation batch.
    batches --locale TAG --out DIR [--gallery DUMP_DIR] [--batch-size N]
        Self-contained translation batches (JSON + Markdown) for the missing
        and stale ids: English text, `# Context:` comment, glossary and
        do-not-translate terms that occur, a length budget, and gallery
        frames of the surface when a `TOP_UI_DUMP` directory is given.
    lint    [--locale TAG] [--font TTF ...]
        Static checks of a translation against en-US: duplicate ids
        (across files too, en-US included), messages without a
        `# Context:` comment (en-US included), leftover locks, attributes, `$variable` names, selector keys and plural categories,
        message references, do-not-translate and glossary terms, and (with
        `--font`) glyph coverage of the given fonts. Exits 1 on a problem.
        Length over budget is printed as a warning only.

The Fluent reader here understands the subset the catalogues use: messages,
terms, attributes, multiline values, selectors and comments. The Rust gate in
`crates/top-i18n` parses with `fluent-syntax` and remains the authority.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import struct
import sys
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
LOCALES = ROOT / "locales"
SOURCE = "en-US"
PSEUDO = "en-XA"
LOCK_SUFFIX = ".lock"
GLOSSARY_NAME = "glossary.txt"
#: Length budget: a translation may take about this much more room.
BUDGET_RATIO = 1.4
#: Messages shorter than this (in English characters) get no budget warning.
BUDGET_MIN_CHARS = 8
#: CLDR plural categories per language, cardinal. Extend with each locale.
PLURAL_CATEGORIES = {
    "en": {"one", "other"},
    "pt": {"one", "many", "other"},
    "es": {"one", "many", "other"},
    "fr": {"one", "many", "other"},
    "it": {"one", "many", "other"},
    "de": {"one", "other"},
    "ja": {"other"},
}
ALL_CATEGORIES = {"zero", "one", "two", "few", "many", "other"}

_ID = r"-?[a-zA-Z][a-zA-Z0-9_-]*"
_ENTRY_RE = re.compile(rf"^({_ID})\s*=\s?(.*)$")
_ATTR_RE = re.compile(r"^\s+\.([a-zA-Z][a-zA-Z0-9_-]*)\s*=\s?(.*)$")
_VAR_RE = re.compile(r"\$([a-zA-Z][a-zA-Z0-9_-]*)")
_REF_RE = re.compile(r"\{\s*(-?[a-zA-Z][a-zA-Z0-9_-]*)(?:\.[a-zA-Z][a-zA-Z0-9_-]*)?\s*(?:\(|\})")
_SELECTOR_RE = re.compile(r"\{\s*\$([a-zA-Z][a-zA-Z0-9_-]*)\s*->")
_VARIANT_RE = re.compile(r"^\s*(\*?)\[\s*([^\]\s]+)\s*\]")
_PLACEABLE_RE = re.compile(r"\{[^{}]*\}")


# --------------------------------------------------------------------------
# Parsing


@dataclass
class Entry:
    """One message or term (`-id`) of a catalogue file."""

    id: str
    file: str
    line: int
    #: The entry's own lines, from the id to its last value or attribute line.
    text: str
    #: The `# ...` comment lines attached directly above it, without `# `.
    comment: list[str] = field(default_factory=list)
    #: The value pattern (None for a message with attributes only).
    value: str | None = None
    #: Attribute name -> pattern, in file order.
    attributes: dict[str, str] = field(default_factory=dict)

    @property
    def is_term(self) -> bool:
        return self.id.startswith("-")

    def context(self) -> str:
        lines = [line for line in self.comment if line.strip()]
        return " ".join(lines)

    def has_context(self) -> bool:
        return any(line.lstrip().startswith("Context:") for line in self.comment)

    def patterns(self) -> list[tuple[str, str]]:
        """(`id` or `id.attr`, pattern) for the value and each attribute."""
        out = []
        if self.value is not None:
            out.append((self.id, self.value))
        for name, pattern in self.attributes.items():
            out.append((f"{self.id}.{name}", pattern))
        return out

    def digest(self) -> str:
        return source_hash(self.text)


@dataclass
class Catalogue:
    tag: str
    entries: dict[str, Entry] = field(default_factory=dict)
    #: Ids defined more than once: (id, file, line).
    duplicates: list[tuple[str, str, int]] = field(default_factory=list)
    #: Lines that are neither comments, entries nor continuations.
    junk: list[tuple[str, int, str]] = field(default_factory=list)


def source_hash(text: str) -> str:
    """SHA-256 of an entry's source text, with line ends normalised."""
    lines = [line.rstrip() for line in text.replace("\r\n", "\n").split("\n")]
    while lines and not lines[-1]:
        lines.pop()
    return hashlib.sha256("\n".join(lines).encode("utf-8")).hexdigest()


def _brace_delta(text: str) -> int:
    return text.count("{") - text.count("}")


def _join_pattern(first: str, rest: list[str]) -> str:
    """A multiline pattern as Fluent sees it: common indent removed."""
    lines = [first.rstrip()] + [line.rstrip() for line in rest]
    indents = [len(line) - len(line.lstrip(" ")) for line in rest if line.strip()]
    common = min(indents) if indents else 0
    body = [lines[0]] + [line[common:] for line in lines[1:]]
    while body and not body[0]:
        body.pop(0)
    while body and not body[-1]:
        body.pop()
    return "\n".join(body)


def parse_ftl(source: str, file: str = "<memory>", catalogue: Catalogue | None = None) -> Catalogue:
    """Parse one `.ftl` file into `catalogue` (a new one when None)."""
    catalogue = catalogue if catalogue is not None else Catalogue(tag="")
    lines = source.replace("\r\n", "\n").split("\n")
    comment: list[str] = []
    index = 0
    while index < len(lines):
        line = lines[index]
        if not line.strip():
            comment = []
            index += 1
            continue
        if line.startswith("#"):
            if line.startswith("##"):
                comment = []
            else:
                comment.append(line[1:].removeprefix(" "))
            index += 1
            continue
        match = _ENTRY_RE.match(line)
        if not match:
            catalogue.junk.append((file, index + 1, line))
            comment = []
            index += 1
            continue
        entry = Entry(id=match.group(1), file=file, line=index + 1, text="", comment=comment)
        comment = []
        start = index
        current_name: str | None = None
        current_first = match.group(2)
        current_rest: list[str] = []
        depth = _brace_delta(current_first)
        last = index
        index += 1

        def flush() -> None:
            pattern = _join_pattern(current_first, current_rest)
            if current_name is None:
                entry.value = pattern if pattern else None
            else:
                entry.attributes[current_name] = pattern

        while index < len(lines):
            line = lines[index]
            if not line.strip():
                # A blank line belongs to the entry only when an indented
                # continuation follows it.
                ahead = index + 1
                while ahead < len(lines) and not lines[ahead].strip():
                    ahead += 1
                if ahead < len(lines) and lines[ahead].startswith((" ", "\t")):
                    current_rest.append("")
                    index += 1
                    continue
                break
            if not line.startswith((" ", "\t")):
                break
            attr = _ATTR_RE.match(line) if depth <= 0 else None
            if attr:
                flush()
                current_name = attr.group(1)
                current_first = attr.group(2)
                current_rest = []
                depth = _brace_delta(current_first)
            else:
                current_rest.append(line)
                depth += _brace_delta(line)
            last = index
            index += 1
        flush()
        entry.text = "\n".join(lines[start : last + 1])
        if entry.id in catalogue.entries:
            catalogue.duplicates.append((entry.id, file, entry.line))
        else:
            catalogue.entries[entry.id] = entry
    return catalogue


def ftl_files(tag: str, root: Path = LOCALES) -> list[Path]:
    return sorted((root / tag).glob("*.ftl"))


def load_catalogue(tag: str, root: Path = LOCALES) -> Catalogue:
    catalogue = Catalogue(tag=tag)
    for path in ftl_files(tag, root):
        parse_ftl(path.read_text(encoding="utf-8"), path.name, catalogue)
    return catalogue


def target_locales(root: Path = LOCALES) -> list[str]:
    """Every translation directory: has `.ftl` files, is not the source."""
    if not root.is_dir():
        return []
    return sorted(
        path.name
        for path in root.iterdir()
        if path.is_dir() and path.name not in (SOURCE, PSEUDO) and any(path.glob("*.ftl"))
    )


# --------------------------------------------------------------------------
# Lock file


LOCK_HEADER = """\
# SPDX-License-Identifier: MPL-2.0
# Generated by tools/i18n/sync.py lock. Do not edit by hand.
# One line per translated id: <id> <SHA-256 of its en-US entry when translated>.
"""


def lock_name(file: str) -> str:
    """The lock beside a catalogue file: `shell.lock` for `shell.ftl`."""
    return file.removesuffix(".ftl") + LOCK_SUFFIX


def read_locks(tag: str, root: Path = LOCALES) -> dict[str, dict[str, str]]:
    """Catalogue file name -> {id: hash}, for each `.ftl` file with a lock."""
    out = {}
    for ftl in ftl_files(tag, root):
        path = ftl.with_name(lock_name(ftl.name))
        if path.is_file():
            out[ftl.name] = _parse_lock(path.read_text(encoding="utf-8"))
    return out


def leftover_locks(tag: str, root: Path = LOCALES) -> list[Path]:
    """Locks with no `.ftl` file beside them (such as the old `sources.lock`)."""
    expected = {lock_name(path.name) for path in ftl_files(tag, root)}
    return sorted(p for p in (root / tag).glob("*" + LOCK_SUFFIX) if p.name not in expected)


def _parse_lock(text: str) -> dict[str, str]:
    out = {}
    for line in text.splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        parts = line.split()
        if len(parts) == 2:
            out[parts[0]] = parts[1]
    return out


def render_lock(entries: dict[str, str]) -> str:
    body = "".join(f"{key} {entries[key]}\n" for key in sorted(entries))
    return LOCK_HEADER + body


def write_locks(tag: str, root: Path = LOCALES) -> dict[str, dict[str, str]]:
    """Write one lock per `.ftl` file of `tag` and delete leftover locks."""
    source = load_catalogue(SOURCE, root)
    target = load_catalogue(tag, root)
    locks: dict[str, dict[str, str]] = {path.name: {} for path in ftl_files(tag, root)}
    for entry_id, entry in target.entries.items():
        if entry_id in source.entries:
            locks[entry.file][entry_id] = source.entries[entry_id].digest()
    for file, lock in locks.items():
        (root / tag / lock_name(file)).write_text(render_lock(lock), encoding="utf-8")
    for path in leftover_locks(tag, root):
        path.unlink()
    return locks


# --------------------------------------------------------------------------
# Status


@dataclass
class Status:
    tag: str
    missing: list[str]
    stale: list[str]
    orphan: list[str]

    @property
    def clean(self) -> bool:
        return not (self.missing or self.stale or self.orphan)


def status(tag: str, root: Path = LOCALES) -> Status:
    source = load_catalogue(SOURCE, root)
    target = load_catalogue(tag, root)
    locks = read_locks(tag, root)
    missing = [key for key in source.entries if key not in target.entries]
    stale = [
        key
        for key, entry in source.entries.items()
        if key in target.entries
        and locks.get(target.entries[key].file, {}).get(key) != entry.digest()
    ]
    orphan = [key for key in target.entries if key not in source.entries]
    return Status(tag, missing, stale, orphan)


# --------------------------------------------------------------------------
# Glossary


@dataclass
class Glossary:
    dnt: list[str] = field(default_factory=list)
    #: tag -> [(english term, [forms])], first form canonical.
    terms: dict[str, list[tuple[str, list[str]]]] = field(default_factory=dict)


def parse_glossary(text: str) -> Glossary:
    glossary = Glossary()
    section: str | None = None
    for raw in text.splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        if line.startswith("[") and line.endswith("]"):
            section = line[1:-1].strip()
            if section != "dnt":
                glossary.terms.setdefault(section, [])
            continue
        if section == "dnt":
            glossary.dnt.append(line)
        elif section is not None and "=" in line:
            english, forms = line.split("=", 1)
            variants = [form.strip() for form in forms.split("|") if form.strip()]
            if english.strip() and variants:
                glossary.terms[section].append((english.strip(), variants))
    return glossary


def load_glossary(root: Path = LOCALES) -> Glossary:
    path = root / GLOSSARY_NAME
    return parse_glossary(path.read_text(encoding="utf-8")) if path.is_file() else Glossary()


def _is_word(char: str) -> bool:
    return char.isascii() and char.isalnum()


def _bounded(text: str, start: int, end: int) -> bool:
    before = text[start - 1] if start > 0 else ""
    after = text[end] if end < len(text) else ""
    return not (before and _is_word(before)) and not (after and _is_word(after))


def contains_dnt(text: str, term: str) -> bool:
    """`term` in `text`, case-sensitive, on ASCII word boundaries."""
    start = text.find(term)
    while start >= 0:
        if _bounded(text, start, start + len(term)):
            return True
        start = text.find(term, start + 1)
    return False


def contains_term(text: str, term: str) -> bool:
    """English glossary `term` in `text`: case-insensitive, word boundary
    at the start, and at the end a boundary or a plural `s` / `es`."""
    haystack = text.lower()
    needle = term.lower()
    start = haystack.find(needle)
    while start >= 0:
        end = start + len(needle)
        before_ok = start == 0 or not _is_word(haystack[start - 1])
        if before_ok:
            for suffix in ("", "s", "es"):
                stop = end + len(suffix)
                if haystack[end:stop] == suffix and (stop >= len(haystack) or not _is_word(haystack[stop])):
                    return True
        start = haystack.find(needle, start + 1)
    return False


def contains_form(text: str, forms: list[str]) -> bool:
    haystack = text.lower()
    return any(form.lower() in haystack for form in forms)


def text_only(pattern: str) -> str:
    """A pattern's literal text: placeables, variant keys and selector
    syntax removed (the text of every selector variant is kept)."""
    out = []
    for line in pattern.split("\n"):
        stripped = line.lstrip()
        if stripped.startswith("}"):
            line = stripped[1:]
        line = _VARIANT_RE.sub("", line)
        line = _SELECTOR_RE.sub("", line)
        previous = None
        while previous != line:
            previous = line
            line = _PLACEABLE_RE.sub("", line)
        out.append(line)
    return "\n".join(out)


def display_length(pattern: str) -> int:
    """Approximate rendered length for budgets: the longest variant line
    of a selector, else the whole text; placeables count as 4 characters."""
    if _SELECTOR_RE.search(pattern):
        candidates = []
        for line in pattern.split("\n"):
            if _VARIANT_RE.match(line):
                candidates.append(_VARIANT_RE.sub("", line))
        prefix = _SELECTOR_RE.split(pattern)[0]
        longest = max(candidates, key=len, default="")
        return _flat_length(prefix) + _flat_length(longest)
    return _flat_length(pattern)


def _flat_length(text: str) -> int:
    count = 0
    depth = 0
    for char in text:
        if char == "{":
            if depth == 0:
                count += 4
            depth += 1
        elif char == "}":
            depth = max(0, depth - 1)
        elif depth == 0 and char != "\n":
            count += 1
    return count


# --------------------------------------------------------------------------
# Structure


def variables(pattern: str) -> set[str]:
    return set(_VAR_RE.findall(pattern))


def references(pattern: str) -> set[str]:
    refs = set()
    for match in _REF_RE.finditer(pattern):
        name = match.group(1)
        if name.isupper() and not name.startswith("-"):
            continue  # a function call such as NUMBER(...)
        refs.add(name)
    return refs


def selectors(pattern: str) -> list[tuple[str, list[str], str | None]]:
    """(variable, variant keys, default key) for each selector, in order."""
    out: list[tuple[str, list[str], str | None]] = []
    stack: list[int] = []
    for line in pattern.split("\n"):
        if stack and line.strip().startswith("}"):
            stack.pop()
        variant = _VARIANT_RE.match(line)
        if variant and stack:
            var, keys, default = out[stack[-1]]
            keys.append(variant.group(2))
            if variant.group(1):
                default = variant.group(2)
            out[stack[-1]] = (var, keys, default)
        for match in _SELECTOR_RE.finditer(line):
            out.append((match.group(1), [], None))
            stack.append(len(out) - 1)
    return out


def is_plural(keys: list[str]) -> bool:
    return bool(keys) and all(key in ALL_CATEGORIES or key.lstrip("-").isdigit() for key in keys)


def plural_categories(tag: str) -> set[str]:
    language = tag.split("-")[0].lower()
    return PLURAL_CATEGORIES.get(language, ALL_CATEGORIES)


@dataclass
class Report:
    errors: list[str] = field(default_factory=list)
    warnings: list[str] = field(default_factory=list)


def lint(tag: str, root: Path = LOCALES, fonts: list[Path] | None = None) -> Report:
    report = Report()
    source = load_catalogue(SOURCE, root)
    target = load_catalogue(tag, root)
    glossary = load_glossary(root)
    terms = glossary.terms.get(tag, [])
    categories = plural_categories(tag)
    for catalogue in (source, target):
        for entry_id, file, line in catalogue.duplicates:
            report.errors.append(f"{catalogue.tag}/{file}:{line}: `{entry_id}` is defined twice")
        for entry in catalogue.entries.values():
            if not entry.is_term and not entry.has_context():
                report.errors.append(
                    f"{catalogue.tag}/{entry.file}:{entry.line}: `{entry.id}` has no `# Context:` comment"
                )
    for path in leftover_locks(tag, root):
        report.errors.append(f"{tag}/{path.name}: no `.ftl` file beside it; run `sync.py lock`")
    for file, line, text in target.junk:
        report.errors.append(f"{tag}/{file}:{line}: unparsed line {text!r}")
    for entry_id, entry in target.entries.items():
        english = source.entries.get(entry_id)
        if english is None:
            report.errors.append(f"{tag}/{entry.file}:{entry.line}: orphan `{entry_id}`")
            continue
        where = f"{tag}/{entry.file}:{entry.line}"
        if english.file != entry.file:
            report.errors.append(f"{where}: `{entry_id}` is in {english.file} in {SOURCE}")
        if (english.value is None) != (entry.value is None):
            report.errors.append(f"{where}: `{entry_id}` value presence differs from {SOURCE}")
        if list(english.attributes) != list(entry.attributes):
            report.errors.append(
                f"{where}: `{entry_id}` attributes {list(entry.attributes)} != {list(english.attributes)}"
            )
        english_patterns = dict(english.patterns())
        for key, pattern in entry.patterns():
            source_pattern = english_patterns.get(key)
            if source_pattern is None:
                continue
            _lint_pattern(report, where, key, source_pattern, pattern, target, categories, glossary.dnt, terms)
    for entry_id in source.entries:
        if entry_id not in target.entries:
            report.errors.append(f"{tag}: missing `{entry_id}`")
    if fonts:
        covered = set()
        for font in fonts:
            covered |= cmap_codepoints(font.read_bytes())
        for path in ftl_files(tag, root):
            for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
                if line.startswith("#"):
                    continue
                for char in line:
                    if char.isprintable() and not char.isspace() and ord(char) not in covered:
                        report.errors.append(
                            f"{tag}/{path.name}:{number}: U+{ord(char):04X} {char!r} not in the bundled fonts"
                        )
    return report


def _lint_pattern(report, where, key, english, pattern, target, categories, dnt, terms) -> None:
    if variables(english) != variables(pattern):
        report.errors.append(
            f"{where}: `{key}` variables {sorted(variables(pattern))} != {sorted(variables(english))}"
        )
    for ref in sorted(references(pattern)):
        if ref not in target.entries:
            report.errors.append(f"{where}: `{key}` references `{ref}`, which this locale lacks")
    source_selectors = selectors(english)
    own_selectors = selectors(pattern)
    source_string = sorted(
        (var, sorted(keys)) for var, keys, _ in source_selectors if not is_plural(keys)
    )
    own_string = sorted((var, sorted(keys)) for var, keys, _ in own_selectors if not is_plural(keys))
    if source_string != own_string:
        report.errors.append(f"{where}: `{key}` selector keys {own_string} != {source_string}")
    for var, keys, _ in source_selectors:
        if not is_plural(keys):
            continue
        numbers = {k for k in keys if k.lstrip("-").isdigit()}
        own_numbers = {
            k for v, ks, _ in own_selectors if v == var for k in ks if k.lstrip("-").isdigit()
        }
        if not numbers <= own_numbers:
            report.errors.append(
                f"{where}: `{key}` drops exact-number variants {sorted(numbers - own_numbers)} of ${var}"
            )
    for var, keys, default in own_selectors:
        if default is None:
            report.errors.append(f"{where}: `{key}` selector on ${var} has no default variant")
        if is_plural(keys):
            bad = [k for k in keys if not k.lstrip("-").isdigit() and k not in categories]
            if bad:
                report.errors.append(
                    f"{where}: `{key}` plural keys {bad} are not categories of this language {sorted(categories)}"
                )
    english_text = text_only(english)
    own_text = text_only(pattern)
    for term in dnt:
        if contains_dnt(english_text, term) and not contains_dnt(own_text, term):
            report.errors.append(f"{where}: `{key}` drops do-not-translate term {term!r}")
    for term, forms in terms:
        if contains_term(english_text, term) and not contains_form(own_text, forms):
            report.errors.append(f"{where}: `{key}` has {term!r} in English but none of {forms}")
    length = display_length(english)
    if length >= BUDGET_MIN_CHARS:
        own = display_length(pattern)
        if own > length * BUDGET_RATIO:
            report.warnings.append(f"{where}: `{key}` is {own} characters, budget {int(length * BUDGET_RATIO)}")


# --------------------------------------------------------------------------
# Fonts


def cmap_codepoints(font: bytes) -> set[int]:
    """Code points of a TrueType/OpenType font's Unicode `cmap` subtables
    (formats 4 and 12)."""
    num_tables = struct.unpack_from(">H", font, 4)[0]
    cmap = None
    for index in range(num_tables):
        tag, _, offset, _ = struct.unpack_from(">4sIII", font, 12 + index * 16)
        if tag == b"cmap":
            cmap = offset
    if cmap is None:
        return set()
    out: set[int] = set()
    count = struct.unpack_from(">H", font, cmap + 2)[0]
    for index in range(count):
        platform, encoding, offset = struct.unpack_from(">HHI", font, cmap + 4 + index * 8)
        if not (platform == 0 or (platform == 3 and encoding in (1, 10))):
            continue
        table = cmap + offset
        fmt = struct.unpack_from(">H", font, table)[0]
        if fmt == 4:
            segments = struct.unpack_from(">H", font, table + 6)[0] // 2
            ends = table + 14
            starts = ends + segments * 2 + 2
            deltas = starts + segments * 2
            ranges = deltas + segments * 2
            for seg in range(segments):
                end = struct.unpack_from(">H", font, ends + seg * 2)[0]
                start = struct.unpack_from(">H", font, starts + seg * 2)[0]
                delta = struct.unpack_from(">h", font, deltas + seg * 2)[0]
                range_offset = struct.unpack_from(">H", font, ranges + seg * 2)[0]
                for code in range(start, end + 1):
                    if code == 0xFFFF:
                        continue
                    if range_offset == 0:
                        glyph = (code + delta) & 0xFFFF
                    else:
                        address = ranges + seg * 2 + range_offset + (code - start) * 2
                        glyph = struct.unpack_from(">H", font, address)[0]
                        if glyph:
                            glyph = (glyph + delta) & 0xFFFF
                    if glyph:
                        out.add(code)
        elif fmt == 12:
            groups = struct.unpack_from(">I", font, table + 12)[0]
            for group in range(groups):
                start, end, glyph = struct.unpack_from(">III", font, table + 16 + group * 12)
                for code in range(start, end + 1):
                    if glyph + (code - start):
                        out.add(code)
    return out


# --------------------------------------------------------------------------
# Batches


def _surface(file: str) -> str:
    return file.removesuffix(".ftl")


def batches(
    tag: str,
    out: Path,
    gallery: Path | None = None,
    batch_size: int = 60,
    root: Path = LOCALES,
) -> list[Path]:
    """Write translation batches for the missing and stale ids of `tag`."""
    current = status(tag, root)
    source = load_catalogue(SOURCE, root)
    target = load_catalogue(tag, root)
    glossary = load_glossary(root)
    terms = glossary.terms.get(tag, [])
    wanted = [key for key in source.entries if key in set(current.missing) | set(current.stale)]
    frames = sorted(gallery.rglob("*.png")) if gallery and gallery.is_dir() else []
    out.mkdir(parents=True, exist_ok=True)
    written = []
    for number, start in enumerate(range(0, len(wanted), max(1, batch_size)), 1):
        items = []
        for key in wanted[start : start + batch_size]:
            entry = source.entries[key]
            english_text = " ".join(text_only(pattern) for _, pattern in entry.patterns())
            surface = _surface(entry.file)
            item = {
                "id": key,
                "file": entry.file,
                "state": "stale" if key in current.stale else "missing",
                "context": entry.context(),
                "source": entry.text,
                "source_sha256": entry.digest(),
                "budget": {
                    name: int(display_length(pattern) * BUDGET_RATIO)
                    for name, pattern in entry.patterns()
                    if display_length(pattern) >= BUDGET_MIN_CHARS
                },
                "do_not_translate": [t for t in glossary.dnt if contains_dnt(english_text, t)],
                "glossary": [
                    {"english": term, "use": forms[0], "accepted": forms}
                    for term, forms in terms
                    if contains_term(english_text, term)
                ],
            }
            if key in target.entries:
                item["previous_translation"] = target.entries[key].text
            if frames:
                variants = {surface, surface.replace("_", "-")}
                item["gallery"] = [
                    str(frame) for frame in frames if any(v in frame.name for v in variants)
                ]
            items.append(item)
        batch = {
            "locale": tag,
            "source_locale": SOURCE,
            "batch": number,
            "instructions": [
                "Translate the value and every attribute; keep ids, attribute names, "
                "$variables, message references and selector keys exactly as written.",
                "Plural selectors use the CLDR categories of the target language "
                f"({', '.join(sorted(plural_categories(tag)))}) plus exact numbers; keep a *default.",
                "Keep every do_not_translate term verbatim and use the glossary term.",
                "Stay within the character budget where one is given.",
            ],
            "glossary": [{"english": t, "use": f[0], "accepted": f} for t, f in terms],
            "do_not_translate": glossary.dnt,
            "messages": items,
        }
        stem = out / f"{tag}-batch-{number:03}"
        json_path = stem.with_suffix(".json")
        json_path.write_text(json.dumps(batch, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        md_path = stem.with_suffix(".md")
        md_path.write_text(_batch_markdown(batch), encoding="utf-8")
        written += [json_path, md_path]
    return written


def _batch_markdown(batch: dict) -> str:
    lines = [f"# {batch['locale']} translation batch {batch['batch']}", ""]
    lines += [f"- {rule}" for rule in batch["instructions"]]
    lines += ["", "## Glossary", ""]
    lines += [f"- {g['english']} → {g['use']}" for g in batch["glossary"]] or ["- (none)"]
    lines += ["", "## Messages", ""]
    for item in batch["messages"]:
        lines.append(f"### `{item['id']}` ({item['file']}, {item['state']})")
        lines.append("")
        if item["context"]:
            lines.append(f"Context: {item['context']}")
        if item["budget"]:
            lines.append("Budget: " + ", ".join(f"{k} ≤ {v}" for k, v in item["budget"].items()))
        if item["do_not_translate"]:
            lines.append("Keep: " + ", ".join(item["do_not_translate"]))
        if item["glossary"]:
            lines.append("Glossary: " + ", ".join(f"{g['english']} → {g['use']}" for g in item["glossary"]))
        for frame in item.get("gallery", []):
            lines.append(f"Frame: {frame}")
        lines += ["", "```fluent", item["source"], "```", ""]
        if "previous_translation" in item:
            lines += ["Previous translation:", "", "```fluent", item["previous_translation"], "```", ""]
    return "\n".join(lines)


# --------------------------------------------------------------------------
# Command line


def _print_status(current: Status) -> None:
    print(
        f"{current.tag}: {len(current.missing)} missing, "
        f"{len(current.stale)} stale, {len(current.orphan)} orphan"
    )
    for label, ids in (("missing", current.missing), ("stale", current.stale), ("orphan", current.orphan)):
        for key in ids:
            print(f"  {label}: {key}")


def main(argv: list[str] | None = None, root: Path = LOCALES) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    commands = parser.add_subparsers(dest="command", required=True)
    status_cmd = commands.add_parser("status", help="missing, stale and orphan ids")
    status_cmd.add_argument("--locale")
    status_cmd.add_argument("--check", action="store_true", help="exit 1 when out of sync")
    lock_cmd = commands.add_parser("lock", help="rewrite the lock beside each .ftl file")
    lock_cmd.add_argument("--locale")
    batch_cmd = commands.add_parser("batches", help="write translation batches")
    batch_cmd.add_argument("--locale", required=True)
    batch_cmd.add_argument("--out", required=True, type=Path)
    batch_cmd.add_argument("--gallery", type=Path)
    batch_cmd.add_argument("--batch-size", type=int, default=60)
    lint_cmd = commands.add_parser("lint", help="static checks of a translation")
    lint_cmd.add_argument("--locale")
    lint_cmd.add_argument("--font", action="append", type=Path, default=[])
    args = parser.parse_args(argv)

    tags = [args.locale] if getattr(args, "locale", None) else target_locales(root)
    for tag in tags:
        if tag == SOURCE or not (root / tag).is_dir():
            parser.error(f"no translation directory locales/{tag}")
    if args.command == "status":
        dirty = False
        for tag in tags:
            current = status(tag, root)
            _print_status(current)
            dirty |= not current.clean
        return 1 if args.check and dirty else 0
    if args.command == "lock":
        for tag in tags:
            locks = write_locks(tag, root)
            print(f"{tag}: locked {sum(map(len, locks.values()))} ids in {len(locks)} files")
        return 0
    if args.command == "batches":
        written = batches(args.locale, args.out, args.gallery, args.batch_size, root)
        print(f"{args.locale}: wrote {len(written) // 2} batches to {args.out}")
        return 0
    failed = False
    for tag in tags:
        report = lint(tag, root, args.font)
        for warning in report.warnings:
            print(f"warning: {warning}")
        for error in report.errors:
            print(f"error: {error}")
        print(f"{tag}: {len(report.errors)} errors, {len(report.warnings)} warnings")
        failed |= bool(report.errors)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
