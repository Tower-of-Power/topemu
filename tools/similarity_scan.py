#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Clean-room similarity scan: our code against checked-out reference emulators.

The scan answers one question for the release check and for the architecture
guardian: is any place in this repository suspiciously close to a reference
source? It reports positions and scores only. It never prints source text, a
name or a value from a reference, so an implementer may read its output.
Policy, and who may open a match: docs/process/CLEAN-ROOM.md.

    tools/similarity_scan.py --references ~/references
    tools/similarity_scan.py --references ~/references --only ares,blastem
    tools/similarity_scan.py --list

`--references` is a directory outside the repository with one checkout per
entry of tools/similarity_references.toml, named after the entry. The tool
downloads nothing and uses only the Python standard library.

Exit status: 0 nothing above the threshold, 1 matches to review, 2 the scan
could not run as asked (missing or wrong checkout, bad allow file, ...).

Code pass
    Every function (and every multi-line C macro) becomes a string of one-byte
    symbols. Comments, types, declaration keywords, parentheses and braces
    disappear; identifiers, member chains, numbers and strings collapse to one
    symbol each; spellings that differ between C and Rust (`case`/`=>`,
    `~`/`!`, `wrapping_add`/`+`) meet in one symbol. Functions are cut into
    overlapping windows, hashed as K-symbol shingles and winnowed (Schleimer,
    Wilkerson and Aiken, 2003). The score of two windows is the number of
    shared fingerprints over the size of the smaller set.

Table pass
    Runs of numeric literals are compared by value, whatever their spelling.
    A match is a run of at least TABLE_RUN equal values that is not trivial
    (few distinct values, or a plain arithmetic progression).

Known misses: functions shorter than about 40 symbols, declarations outside
functions, assembly, tables whose entries hold names or expressions, and code
that was restructured rather than renamed. A clean run is evidence, not proof.
"""

from __future__ import annotations

import argparse
import bisect
import fnmatch
import hashlib
import json
import multiprocessing
import os
import re
import subprocess
import sys
import time
import tomllib
import zlib
from collections import Counter, defaultdict
from pathlib import Path
from typing import NamedTuple

REPO = Path(__file__).resolve().parent.parent
MANIFEST = REPO / "tools" / "similarity_references.toml"
ALLOW = REPO / "tools" / "similarity_allow.toml"

RUST = {".rs"}
C_FAMILY = {".c", ".cc", ".cpp", ".cxx", ".h", ".hh", ".hpp", ".hxx", ".inc", ".inl", ".ipp"}
SKIP_DIRS = {"target", "node_modules"}
# Third-party code that we ship under its own licence. List exact paths here,
# never a directory name, so that nothing can be hidden from the scan by name.
OWN_EXCLUDE = ("crates/top-rcheevos/vendor",)

K = 12  # symbols per shingle
WINNOW = 5  # any shared run of K + WINNOW - 1 symbols shares a fingerprint
WINDOW = 240  # symbols per window, about 30 to 40 lines
STRIDE = WINDOW // 2
MIN_SHARED = 8  # fingerprints; below this a score means nothing
MIN_DISTINCT = 5  # distinct symbols in a shingle; drops `x = 1; y = 2; ...`
MAX_COMMON = 100  # a fingerprint in more of our windows than this is an idiom

# Code score that fails. Unrelated code stays below 0.3; a renamed and
# reordered translation scores about 0.6 (tools/tests/test_similarity_scan.py).
THRESHOLD = 0.4

TABLE_K = 8
TABLE_RUN = 16
TABLE_WINNOW = TABLE_RUN - TABLE_K + 1  # every run of TABLE_RUN is anchored
TABLE_DISTINCT = 6

TOKEN = re.compile(
    r"""
    (?P<skip>//[^\n]*|/\*.*?(?:\*/|\Z))
  | (?P<pre>^[ \t]*\#[ \t]*[a-z]+(?:[^\n\\]|\\.)*)
  | (?P<attr>\#!?\[[^\]\n]*\])
  | (?P<str>\bb?r(?P<h>\#*)".*?"(?P=h)|(?:\b(?:b|c|L|u8|u|U))?"(?:[^"\\]|\\.)*")
  | (?P<chr>\bb?'(?:\\(?:x[0-9a-fA-F]+|u\{[^}\n]*\}|[0-7]+|.)|[^\\'\n])'|'(?!\w+'))
  | (?P<life>'\w+)
  | (?P<num>0[xX](?:[pP][+-]\d|\.[0-9a-fA-F]|'\w|\w)*|\d(?:[eE][+-]\d|\.\d|'\d|\w)*|\.\d(?:[eE][+-]\d|\w)*)
  | (?P<id>(?:(?:->|\.|::)\s*)?[A-Za-z_]\w*!?(?:\s*(?:->|\.(?!\.)|::)\s*\w+)*)
  | (?P<op><<=|>>=|\.\.[.=]?|&&|\|\||\+\+|--|=>|->|::|<<|>>|[-+*/%&|^=!<>]=|[-+*/%&|^=!<>~?:;,.(){}\[\]])
    """,
    re.VERBOSE | re.DOTALL | re.MULTILINE,
)
# `)` of these does not end a parameter list.
ATTRIBUTES = {"alignas", "__attribute__", "__declspec", "decltype"}

DROP = set(
    """
    let mut pub ref move unsafe extern crate where impl dyn fn as in use mod
    static const constexpr inline register volatile struct union enum typename
    class signed unsigned int char short long void float double auto bool
    override final noexcept break
    u8 u16 u32 u64 u128 usize i8 i16 i32 i64 i128 isize f32 f64
    uint8_t uint16_t uint32_t uint64_t int8_t int16_t int32_t int64_t size_t
    uint8 uint16 uint32 uint64 int8 int16 int32 int64 uint u_int uintptr_t
    U8 U16 U32 U64 S8 S16 S32 S64 s8 s16 s32 s64 UINT8 UINT16 UINT32 UINT64
    INT8 INT16 INT32 INT64 offs_t
    """.split()
)
TYPES = {w for w in DROP if any(c.isdigit() for c in w)} | {
    "int", "char", "short", "long", "void", "float", "double", "auto", "bool",
    "unsigned", "signed", "usize", "isize", "uint", "size_t", "offs_t",
}  # fmt: skip

_OPS = (
    "<<= >>= && || => << >> += -= *= /= %= &= |= ^= == != <= >= "
    "+ - * / % & | ^ = ! < > [ .."
).split()
SYMBOL = {op: 40 + n for n, op in enumerate(_OPS)}
SYMBOL.update({"~": SYMBOL["!"], "..=": SYMBOL[".."], "...": SYMBOL[".."]})
IDENT, NUMBER, STRING, IF, ELSE, LOOP, SWITCH, RETURN, GOTO, CALL = range(1, 11)
CASE = SYMBOL["=>"]
NOT_EQUAL = SYMBOL["!="]
KEYWORD = {
    "if": IF, "else": ELSE, "while": LOOP, "for": LOOP, "loop": LOOP, "do": LOOP,
    "switch": SWITCH, "match": SWITCH, "return": RETURN, "continue": GOTO, "goto": GOTO,
}  # fmt: skip
METHOD = {
    "add": SYMBOL["+"], "sub": SYMBOL["-"], "mul": SYMBOL["*"], "div": SYMBOL["/"],
    "rem": SYMBOL["%"], "shl": SYMBOL["<<"], "shr": SYMBOL[">>"],
}  # fmt: skip
WRAPPING = re.compile(r"^(.*?)(?:\.|->|::)?\s*(?:wrapping|overflowing|saturating)_([a-z]+)$", re.DOTALL)


class Problem(Exception):
    """The scan cannot run as asked. The message never quotes a source."""


class Window(NamedTuple):
    first: int  # line
    last: int
    prints: frozenset[int]
    function: int  # index of the function in its file
    digest: str  # of the whole function


class Table(NamedTuple):
    values: tuple
    lines: tuple[int, ...]


class Match(NamedTuple):
    kind: str
    score: float  # code: 0..1; table: share of our table that matched
    shared: int  # fingerprints, or equal values
    ours: str
    our_lines: tuple[int, int]
    reference: str
    path: str
    lines: tuple[int, int]
    id: str


# ---------------------------------------------------------------- lexing


def number_value(text: str, rust: bool) -> int | float | None:
    """The value of a numeric literal, or None when it cannot be read."""
    body = text.replace("_", "").replace("'", "").lower()
    prefix = body[:2]
    try:
        if prefix == "0x" and ("p" in body or "." in body):
            return float.fromhex(body.rstrip("fl") if "p" in body else body)
        if prefix == "0x":
            return int(re.match(r"0x[0-9a-f]+", body)[0], 16)
        if prefix == "0b":
            return int(re.match(r"0b[01]+", body)[0], 2)
        if prefix == "0o":
            return int(re.match(r"0o[0-7]+", body)[0], 8)
        text = re.match(r"\d*(?:\.\d+)?(?:e[+-]?\d+)?", body)[0]
        if "." in text or "e" in text:
            return float(text)
        if not rust and len(text) > 1 and text[0] == "0":
            return int(text, 8)
        return int(text)
    except (TypeError, ValueError, OverflowError):
        return None


def analyse(text: str, rust: bool) -> tuple[list[Window], list[Table]]:
    """The code windows and the numeric tables of one source file."""
    newlines = [m.start() for m in re.finditer("\n", text)]

    def line(offset: int) -> int:
        return bisect.bisect_left(newlines, offset) + 1

    windows: list[Window] = []
    tables: list[Table] = []
    functions = 0

    out = bytearray()  # symbols of the current function
    at: list[int] = []  # their offsets
    inside = False
    depth = 0
    pending = False  # Rust: `fn` seen, body not yet. C: parameter list seen
    parens = 0  # C, outside functions
    attribute = False  # C: inside the parentheses of an attribute
    members = False  # C++: after the `:` of a constructor
    braces = 0  # C++: open braces of `: member{value}`
    name = ""  # the previous token, if it is a word
    squares = 0
    case = False
    operand = False  # the previous token ends an operand
    after_type = False
    previous = ""  # the previous operator
    run: list = []  # numeric values of the current run
    run_at: list[int] = []
    negative = False

    def end_function() -> None:
        nonlocal functions, inside
        inside = False
        found = cut_windows(bytes(out), at, line, functions)
        if found:
            windows.extend(found)
            functions += 1
        out.clear()
        at.clear()

    def end_run() -> None:
        if len(run) >= TABLE_RUN:
            tables.append(Table(tuple(run), tuple(line(o) for o in run_at)))
        run.clear()
        run_at.clear()

    for token in TOKEN.finditer(text):
        kind = token.lastgroup
        if kind == "h":
            kind = "str"
        if kind == "skip" or kind == "attr" or kind == "life":
            continue
        start = token.start()
        word = token[0]
        before, name = name, word if kind == "id" else ""

        if kind == "id":
            operand = True
            typed, after_type = after_type, False
            symbol = KEYWORD.get(word)
            if symbol is not None:
                operand = False
            elif word in DROP:
                if word == "fn" and rust and not inside:
                    pending = True
                after_type = word in TYPES or typed
                if word not in TYPES and run:
                    end_run()
                operand = word in TYPES
                continue
            elif word == "case" and not rust:
                case = True
                operand = False
                continue
            elif rust and word.split(":", 1)[0] in TYPES:
                continue  # `u32::from`, `u8::MAX`
            if run:
                end_run()
            if not inside:
                continue
            if word == "default" and not rust:
                case = True
            if symbol is None:
                wrapped = WRAPPING.match(word) if rust and "ing_" in word else None
                if wrapped and wrapped[2] in METHOD:
                    if wrapped[1]:
                        out.append(IDENT)
                        at.append(start)
                    symbol = METHOD[wrapped[2]]
                else:
                    symbol = CALL if text.startswith("(", token.end()) else IDENT
            out.append(symbol)
            at.append(start)
            continue

        after_c_type, after_type = after_type and not rust, False

        if kind == "op":
            if not rust and not inside:
                # At file scope, a parameter list and then a `{` before any
                # `;`, `=` or `}` is a definition, whatever stands between
                # them (`const`, `-> int`, `requires`, `try`, initialisers).
                if word == "(":
                    if parens == 0:
                        attribute = before in ATTRIBUTES
                    parens += 1
                elif word == ")":
                    parens = max(0, parens - 1)
                    if parens == 0 and not attribute:
                        pending = True
                elif word == "{" and pending and (braces or members and (before or previous == ">")):
                    braces += 1
                    previous = word
                    operand = False
                    continue
                elif word == "}" and braces:
                    braces -= 1
                    previous = word
                    operand = False
                    continue
                elif word == ":" and pending:
                    members = True
                elif word in ";}" or word == "=" and parens == 0:
                    pending = members = False
                    parens = braces = 0
            previous = word
            if word == "{":
                if inside:
                    depth += 1
                elif pending:
                    inside, pending, members, parens, depth = True, False, False, 0, 1
                operand = False
                continue
            if word == "}":
                if inside:
                    depth -= 1
                    # Conditional compilation can unbalance the count. A brace
                    # in the first column always closes a top-level item.
                    if depth == 0 or start == 0 or text[start - 1] == "\n":
                        end_function()
                operand = False
                continue
            if word == "[":
                squares += 1
            elif word == "]":
                squares -= 1
            elif word == ";" and rust and pending and squares <= 0:
                pending = False
            if run and word not in ",()[]":
                if word in "+-" and not operand:
                    negative = word == "-"
                else:
                    end_run()
            elif word == "-" and not operand:
                negative = True
            unary = not operand
            operand = word == ")" or word == "]"
            if not inside:
                continue
            if word == ":":
                if case:
                    case = False
                    out.append(CASE)
                    at.append(start)
                continue
            if word in ("++", "--"):
                out.append(SYMBOL[word[0] + "="])
                out.append(NUMBER)
                at.extend((start, start))
                operand = not unary
                continue
            if word == "?":
                if not rust:
                    out.append(IF)
                    at.append(start)
                continue
            if word in "&*" and (unary or after_c_type):
                continue  # borrow, dereference, pointer declaration
            symbol = SYMBOL.get(word)
            if symbol is not None:
                out.append(symbol)
                at.append(start)
            continue

        if kind == "num" or kind == "chr":
            operand = True
            if kind == "num":
                value = number_value(word, rust)
                if value is None:
                    end_run()
                else:
                    run.append(-value if negative else value)
                    run_at.append(start)
            elif run:
                end_run()
            negative = False
            if inside:
                if kind == "num" and value == 0 and out and out[-1] == NOT_EQUAL:
                    out.pop()  # `x & 1 != 0` is `x & 1` in a C condition
                    at.pop()
                else:
                    out.append(NUMBER)
                    at.append(start)
        elif kind == "str":
            operand = True
            if run:
                end_run()
            if inside:
                out.append(STRING)
                at.append(start)
        elif kind == "pre" and not rust and not inside and "\n" in word:
            macro = re.match(r"\s*#\s*define\s+\w+(?:\([^)]*\))?", word)
            if macro:
                # Lex the body as if it were a function of its own.
                body = " " * macro.end() + word[macro.end() :].replace("\\\n", " \n")
                shift = line(start) - 1
                for found in analyse("void f(){" + body + "\n}", False)[0]:
                    windows.append(
                        found._replace(
                            first=found.first + shift, last=found.last + shift, function=functions
                        )
                    )
                functions += 1
    if inside:
        end_function()
    end_run()
    return windows, tables


# ---------------------------------------------------------- fingerprints


def fingerprints(stream: bytes) -> list[tuple[int, int]]:
    """(position, hash) of the winnowed shingles of a symbol string."""
    # crc32 is stable between runs and machines, unlike hash(). Its rare
    # collisions cannot reach MIN_SHARED on their own.
    crc = zlib.crc32
    hashes = [crc(stream[i : i + K]) for i in range(len(stream) - K + 1)]
    chosen = []
    previous = -1
    for i in range(max(1, len(hashes) - WINNOW + 1) if hashes else 0):
        group = hashes[i : i + WINNOW]
        value = min(group)
        if value != previous:
            previous = value
            position = i + group.index(value)
            if len(set(stream[position : position + K])) >= MIN_DISTINCT:
                chosen.append((position, value))
    return chosen


def cut_windows(stream: bytes, at: list[int], line, function: int) -> list[Window]:
    if len(stream) < K:
        return []
    chosen = fingerprints(stream)
    if len(chosen) < MIN_SHARED:
        return []
    digest = hashlib.blake2b(stream, digest_size=8).hexdigest()
    found = []
    begin = 0
    while True:
        end = begin + WINDOW
        if len(stream) - end < STRIDE // 2:
            end = len(stream)  # no sliver at the end
        prints = frozenset(v for p, v in chosen if begin <= p < end)
        if len(prints) >= MIN_SHARED:
            found.append(Window(line(at[begin]), line(at[end - 1]), prints, function, digest))
        if end == len(stream):
            return found
        begin += STRIDE


def table_anchors(values: tuple) -> list[tuple[int, int]]:
    # The hash of a tuple of numbers does not depend on PYTHONHASHSEED.
    hashes = [hash(values[i : i + TABLE_K]) for i in range(len(values) - TABLE_K + 1)]
    chosen = []
    previous = -1
    for i in range(max(1, len(hashes) - TABLE_WINNOW + 1)):
        group = hashes[i : i + TABLE_WINNOW]
        position = i + group.index(min(group))
        if position != previous:
            previous = position
            chosen.append((position, hashes[position]))
    return chosen


def trivial_table(values: tuple) -> bool:
    if len(set(values)) < TABLE_DISTINCT:
        return True
    step = values[1] - values[0]
    return all(b - a == step for a, b in zip(values, values[1:]))


# ------------------------------------------------------------- comparing


class Index:
    """Our tree, ready to be compared with one reference file at a time."""

    def __init__(self) -> None:
        self.windows: list[tuple[str, Window]] = []
        self.tables: list[tuple[str, Table, str]] = []
        self.by_print: dict[int, list[int]] = {}
        self.by_anchor: dict[int, list[tuple[int, int]]] = {}
        self.sizes: list[int] = []
        self.common: frozenset[int] = frozenset()

    def add(self, path: str, windows: list[Window], tables: list[Table]) -> None:
        self.windows.extend((path, w) for w in windows)
        for table in tables:
            if not trivial_table(table.values):
                digest = hashlib.blake2b(repr(table.values).encode(), digest_size=8).hexdigest()
                self.tables.append((path, table, digest))

    def finish(self) -> None:
        by_print = defaultdict(list)
        for number, (_, window) in enumerate(self.windows):
            for value in window.prints:
                by_print[value].append(number)
        self.common = frozenset(v for v, where in by_print.items() if len(where) > MAX_COMMON)
        self.by_print = {v: where for v, where in by_print.items() if v not in self.common}
        self.sizes = [len(w.prints - self.common) for _, w in self.windows]
        # The dictionary now holds the prints; the copies are only memory.
        empty = frozenset()
        self.windows = [(p, w._replace(prints=empty)) for p, w in self.windows]
        by_anchor = defaultdict(list)
        for number, (_, table, _) in enumerate(self.tables):
            for offset, value in table_anchors(table.values):
                by_anchor[value].append((number, offset))
        self.by_anchor = dict(by_anchor)

    def compare(
        self, reference: str, path: str, windows: list[Window], tables: list[Table], report: float
    ) -> list[Match]:
        return self._code(reference, path, windows, report) + self._tables(reference, path, tables)

    def _code(self, reference: str, path: str, windows: list[Window], report: float) -> list[Match]:
        best: dict[tuple, Match] = {}
        for theirs in windows:
            size = len(theirs.prints - self.common)
            if size < MIN_SHARED:
                continue
            shared = Counter()
            for value in theirs.prints:
                where = self.by_print.get(value)
                if where:
                    shared.update(where)
            for number, count in shared.items():
                if count < MIN_SHARED:
                    continue
                score = count / min(size, self.sizes[number])
                if score < report:
                    continue
                ours_path, ours = self.windows[number]
                key = (ours_path, ours.function)
                old = best.get(key)
                span, their_span = (ours.first, ours.last), (theirs.first, theirs.last)
                if old and (old.score, old.shared) >= (score, count):
                    continue
                identity = match_id("code", ours_path, ours.digest, reference, path)
                best[key] = Match(
                    "code", score, count, ours_path, span, reference, path, their_span, identity
                )
        return list(best.values())

    def _tables(self, reference: str, path: str, tables: list[Table]) -> list[Match]:
        best: dict[int, Match] = {}
        for theirs in tables:
            covered: dict[tuple[int, int], int] = {}
            b = theirs.values
            for offset, value in table_anchors(b):
                for number, own_offset in self.by_anchor.get(value, ()):
                    diagonal = (number, own_offset - offset)
                    if covered.get(diagonal, -1) >= offset:
                        continue
                    ours_path, ours, digest = self.tables[number]
                    a = ours.values
                    i, j = own_offset, offset
                    while i and j and a[i - 1] == b[j - 1]:
                        i, j = i - 1, j - 1
                    end, their_end = own_offset, offset
                    while end < len(a) and their_end < len(b) and a[end] == b[their_end]:
                        end, their_end = end + 1, their_end + 1
                    covered[diagonal] = their_end
                    length = end - i
                    if length < TABLE_RUN or trivial_table(a[i:end]):
                        continue
                    old = best.get(number)
                    if old and old.shared >= length:
                        continue
                    best[number] = Match(
                        "table",
                        length / len(a),
                        length,
                        ours_path,
                        (ours.lines[i], ours.lines[end - 1]),
                        reference,
                        path,
                        (theirs.lines[j], theirs.lines[their_end - 1]),
                        match_id("table", ours_path, digest),
                    )
        return list(best.values())


def match_id(*parts: str) -> str:
    """Names a match in the allow file. It changes when our side changes.

    A code match belongs to one reference file. A table match does not: whether
    the values are hardware facts has one answer for every reference.
    """
    return hashlib.blake2b("\0".join(parts).encode(), digest_size=6).hexdigest()


# ----------------------------------------------------------------- files


def sources(root: Path, only: list[str], exclude: tuple[str, ...] = ()) -> list[str]:
    """Relative paths below root, sorted. Symbolic links are not followed."""
    found = []
    for folder, folders, files in os.walk(root):
        relative = Path(folder).relative_to(root)
        folders[:] = [
            d
            for d in folders
            if not d.startswith(".")
            and d not in SKIP_DIRS
            and (relative / d).as_posix() not in exclude
        ]
        for name in files:
            if os.path.splitext(name)[1].lower() not in RUST | C_FAMILY:
                continue
            path = (relative / name).as_posix()
            if only and not any(fnmatch.fnmatchcase(path, p) for p in only):
                continue
            if not os.path.islink(os.path.join(folder, name)):
                found.append(path)
    return sorted(found)


def analyse_file(job: tuple[str, str]) -> tuple[str, list[Window], list[Table]]:
    root, path = job
    try:
        text = Path(root, path).read_bytes().decode("utf-8", "replace").replace("\r\n", "\n")
        return path, *analyse(text, os.path.splitext(path)[1].lower() in RUST)
    except (OSError, RecursionError) as error:
        # The class only: a message could quote the file.
        raise Problem(f"cannot read {path}: {type(error).__name__}") from None


_INDEX = Index()
_REPORT = 1.0


def compare_file(job: tuple[str, str, str]) -> list[Match]:
    reference, root, path = job
    _, windows, tables = analyse_file((root, path))
    return _INDEX.compare(reference, path, windows, tables, _REPORT)


def parallel(function, jobs: list, workers: int, chunk: int = 16):
    """Results in job order, so that the report never depends on timing."""
    if workers <= 1 or len(jobs) < 2 * chunk:
        yield from map(function, jobs)
        return
    # fork shares the index with the workers instead of copying it.
    methods = multiprocessing.get_all_start_methods()
    if "fork" not in methods:
        yield from map(function, jobs)
        return
    with multiprocessing.get_context("fork").Pool(workers) as pool:
        yield from pool.imap(function, jobs, chunk)


# ------------------------------------------------- manifest and allow file


class Reference(NamedTuple):
    name: str
    url: str
    commit: str  # empty for a release archive or an unpinned entry
    archive_sha256: str
    paths: list[str]


def load_toml(path: Path) -> dict:
    try:
        return tomllib.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        raise Problem(f"{path}: {error}") from None


def load_manifest(path: Path) -> list[Reference]:
    entries = []
    for row in load_toml(path).get("reference", []):
        unknown = set(row) - {"name", "url", "commit", "archive_sha256", "paths", "scope", "note"}
        entry = Reference(
            row.get("name", ""),
            row.get("url", ""),
            row.get("commit", ""),
            row.get("archive_sha256", ""),
            row.get("paths", []),
        )
        if unknown or not re.fullmatch(r"[a-z0-9][a-z0-9._-]*", entry.name) or not entry.url:
            raise Problem(f"{path}: bad entry {entry.name!r} (needs name and url; unknown keys: {sorted(unknown)})")
        if entry.commit and not re.fullmatch(r"[0-9a-f]{40}", entry.commit):
            raise Problem(f"{path}: {entry.name}: commit must be a full SHA-1")
        entries.append(entry)
    names = [e.name for e in entries]
    if not entries or len(set(names)) != len(names):
        raise Problem(f"{path}: no entries, or a repeated name")
    return entries


def load_allow(path: Path) -> dict[str, dict]:
    allowed = {}
    for row in load_toml(path).get("allow", []):
        text = [row.get(key) for key in ("id", "kind", "ours", "reason")]
        if not all(isinstance(t, str) and t.strip() for t in text) or row["kind"] not in ("code", "table"):
            raise Problem(f"{path}: every [[allow]] needs id, kind (code or table), ours and reason")
        if row["id"] in allowed:
            raise Problem(f"{path}: {row['id']} appears twice")
        allowed[row["id"]] = row
    return allowed


def is_allowed(match: Match, allowed: dict[str, dict]) -> bool:
    row = allowed.get(match.id)
    return row is not None and row["kind"] == match.kind and row["ours"] == match.ours


def check_checkout(entry: Reference, root: Path) -> str:
    """How far the checkout is known to be the pinned source."""
    if not root.is_dir():
        raise Problem(f"{entry.name}: no directory {entry.name} below --references")
    if not entry.commit:
        return "release archive, not checked" if entry.archive_sha256 else "NOT PINNED"
    git = ["git", "-c", f"safe.directory={root.resolve()}", "-C", str(root)]
    environment = {**os.environ, "GIT_CEILING_DIRECTORIES": str(root.resolve().parent)}
    try:
        head = subprocess.run(
            [*git, "rev-parse", "HEAD"], capture_output=True, text=True, env=environment
        ).stdout.strip()
    except OSError:
        head = ""
    if head != entry.commit:
        raise Problem(f"{entry.name}: expected commit {entry.commit}, found {head or 'no git checkout'}")
    return "pinned"


# ------------------------------------------------------------------ main


def scan(
    repo: Path, references: list[tuple[str, Path, list[str]]], report: float, workers: int, log=lambda _: None
) -> list[Match]:
    global _INDEX, _REPORT
    begin = time.monotonic()
    index = Index()
    own = sources(repo, [], OWN_EXCLUDE)
    if not own:
        raise Problem("no source files in the repository tree")
    for path, windows, tables in parallel(analyse_file, [(str(repo), p) for p in own], workers):
        index.add(path, windows, tables)
    index.finish()
    log(
        f"ours: {len(own)} files, {len(index.windows)} code windows, "
        f"{len(index.tables)} tables, {time.monotonic() - begin:.1f} s"
    )
    _INDEX, _REPORT = index, report
    matches = []
    for name, root, only in references:
        begin = time.monotonic()
        files = sources(root, only)
        if not files:
            raise Problem(f"{name}: no C, C++ or Rust files; wrong directory or wrong paths")
        for found in parallel(compare_file, [(name, str(root), p) for p in files], workers):
            matches.extend(found)
        log(f"{name}: {len(files)} files, {time.monotonic() - begin:.1f} s")
    return sorted(matches, key=lambda m: (m.kind, -m.score, -m.shared, m.ours, m.our_lines, m.reference, m.path))


def show(match: Match) -> str:
    unit = "equal values" if match.kind == "table" else "shared fingerprints"
    return (
        f"{match.kind:5} {match.score:4.0%} {match.shared:5} {unit}  id {match.id}\n"
        f"      ours      {match.ours}:{match.our_lines[0]}-{match.our_lines[1]}\n"
        f"      reference {match.reference}:{match.path}:{match.lines[0]}-{match.lines[1]}"
    )


def fraction(text: str) -> float:
    value = float(text)
    if not 0 < value <= 1:
        raise argparse.ArgumentTypeError("must be above 0 and at most 1")
    return value


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Report code and tables of ours that are too close to a reference emulator. "
        "Prints positions and scores, never source text.",
        epilog="Exit status: 0 clean, 1 matches to review, 2 the scan could not run.",
    )
    parser.add_argument("--references", type=Path, help="directory with one checkout per manifest entry")
    parser.add_argument("--repo", type=Path, default=REPO, help="tree to check (default: this repository)")
    parser.add_argument("--manifest", type=Path, default=MANIFEST)
    parser.add_argument("--allow", type=Path, default=ALLOW, help="accepted matches")
    parser.add_argument("--only", help="comma-separated manifest names; the default is all of them")
    parser.add_argument("--threshold", type=fraction, default=THRESHOLD, help="code score that fails (default %(default)s)")
    parser.add_argument("--report", type=fraction, help="also list code matches from this score, without failing")
    parser.add_argument("--json", type=Path, help="also write the matches to this file")
    parser.add_argument("--jobs", type=int, default=min(4, os.cpu_count() or 1))
    parser.add_argument("--list", action="store_true", help="print the manifest and stop")
    options = parser.parse_args(argv)
    try:
        return run(options)
    except Problem as problem:
        print(f"similarity_scan: {problem}", file=sys.stderr)
        return 2


def run(options: argparse.Namespace) -> int:
    manifest = load_manifest(options.manifest)
    if options.list:
        for entry in manifest:
            pin = entry.commit or (f"archive sha256 {entry.archive_sha256}" if entry.archive_sha256 else "NOT PINNED")
            print(f"{entry.name}\t{entry.url}\t{pin}")
        return 0
    if options.references is None:
        raise Problem("--references is required")
    repo, base = options.repo.resolve(), options.references.resolve()
    if base == repo or repo in base.parents or base in repo.parents:
        raise Problem("--references must be outside the repository: reference sources never enter it")
    allowed = load_allow(options.allow)
    if options.only:
        names = set(options.only.split(","))
        missing = names - {e.name for e in manifest}
        if missing:
            raise Problem(f"not in the manifest: {', '.join(sorted(missing))}")
        manifest = [e for e in manifest if e.name in names]
    states = {}
    problems = []
    for entry in manifest:
        try:
            states[entry.name] = check_checkout(entry, base / entry.name)
        except Problem as problem:
            problems.append(str(problem))
    if problems:
        raise Problem("\n  ".join(["incomplete references (use --only for a partial scan)", *problems]))

    matches = scan(
        repo,
        [(e.name, base / e.name, e.paths) for e in manifest],
        min(options.report or 1.0, options.threshold),
        options.jobs,
        lambda text: print(text, file=sys.stderr, flush=True),
    )
    accepted = [m for m in matches if is_allowed(m, allowed)]
    pending = [m for m in matches if not is_allowed(m, allowed)]
    failing = [m for m in pending if m.kind == "table" or m.score >= options.threshold]
    below = [m for m in pending if m.kind == "code" and m.score < options.threshold]

    for title, group in (
        ("CODE to review", [m for m in failing if m.kind == "code"]),
        ("TABLES to review (hardware-defined values match by nature)", [m for m in failing if m.kind == "table"]),
        ("Code below the threshold", below),
    ):
        if group:
            print(f"== {title}: {len(group)}")
            for match in group:
                print(show(match))
    print("== References" + (" (PARTIAL scan, --only)" if options.only else ""))
    for name, state in states.items():
        print(f"{name}: {state}")
    if not options.only:
        used = {m.id for m in accepted}
        for identity in sorted(set(allowed) - used):
            print(f"allow entry without a match, remove it: {identity} {allowed[identity]['ours']}")
    print(f"== {len(failing)} to review, {len(accepted)} accepted in the allow file, {len(below)} below the threshold")
    if options.json:
        rows = [{**m._asdict(), "allowed": is_allowed(m, allowed)} for m in matches]
        options.json.write_text(json.dumps(rows, indent=1) + "\n", encoding="utf-8")
    return 1 if failing else 0


if __name__ == "__main__":
    sys.exit(main())
