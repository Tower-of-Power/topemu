#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Helpers for the test jobs of `.github/workflows/ci.yml`.

    filter blocking|quarantine   print the cargo-nextest filter of a job
    shards <list.json>           print how many shards the listed tests need, and
                                 to stderr the number of tests per crate
    report <junit.xml>           print a Markdown summary: failures, and the
                                 tests that skipped themselves

libtest has no result for a test that decides at run time that it cannot run,
so such a test counts as passed. By convention it prints a line that contains
"skip" or "unset"; `report` lists them, so a missing file is visible.
"""

import json
from pathlib import Path
import re
import sys
import xml.etree.ElementTree as ET

LIST = Path(__file__).with_name("quarantine.txt")
#: Tests with their own `main` function. cargo-nextest cannot list them, and
#: the build job runs them with `cargo test`.
OWN_MAIN = ("top-gfx-sdl::conformance", "top-platform-sdl::dummy")
#: The full suite has about 17500 tests and fills six shards.
SHARD, SHARDS = 3000, 6
SKIPPED = re.compile(r"^.*\b(?:skip(?:s|ped|ping)?|unset)\b.*$", re.I | re.M)


def quarantine(text):
    rows = []
    for number, line in enumerate(text.splitlines(), 1):
        if not line.strip() or line.startswith("#"):
            continue
        fields = line.split()
        # The names go into a filter expression, so nothing else may pass.
        if not re.fullmatch(r"[\w-]+ [\w:-]+ #\d+", " ".join(fields), re.A):
            raise ValueError(f"{LIST.name}:{number}: expected <package> <test> #<issue>")
        rows.append(tuple(fields))
    if len(set(row[:2] for row in rows)) != len(rows):
        raise ValueError(f"{LIST.name}: a test is listed twice")
    return rows


def filter_for(kind, rows):
    held = " or ".join(f"(package(={package}) and test(={test}))" for package, test, _ in rows)
    if kind == "quarantine":
        return held or "none()"
    if kind != "blocking":
        raise ValueError(f"unknown filter: {kind}")
    own_main = " or ".join(f"binary_id(={name})" for name in OWN_MAIN)
    return f"not ({own_main})" + (f" and not ({held})" if held else "")


def count(listing):
    """Tests per crate that the filter of `cargo nextest list --message-format json` keeps."""
    counts = {}
    for suite in listing["rust-suites"].values():
        kept = sum(test["filter-match"]["status"] == "matches" for test in suite["testcases"].values())
        if kept:
            counts[suite["package-name"]] = counts.get(suite["package-name"], 0) + kept
    return counts


def shards(total):
    return max(1, min(SHARDS, -(-total // SHARD)))


def report(xml):
    passed, failed, skipped = 0, [], []
    for case in ET.fromstring(xml).iter("testcase"):
        name = f"{case.get('classname')} {case.get('name')}"
        if case.find("failure") is not None or case.find("error") is not None:
            failed.append(name)
            continue
        passed += 1
        output = "\n".join(case.findtext(tag) or "" for tag in ("system-out", "system-err"))
        # libtest's own summary line says "0 ignored" and never "skipped".
        line = SKIPPED.search(output)
        if line:
            skipped.append((name, line.group().strip()[:160]))
    lines = [f"{passed} passed, {len(failed)} failed, {len(skipped)} of the passed skipped themselves."]
    if failed:
        lines += ["", "Failed:", ""] + [f"- `{name}`" for name in failed]
    if skipped:
        lines += ["", "<details><summary>Skipped themselves</summary>", ""]
        lines += [f"- `{name}`: {why}" for name, why in skipped] + ["", "</details>"]
    return "\n".join(lines)


def main(args):
    if len(args) == 2 and args[0] == "filter":
        print(filter_for(args[1], quarantine(LIST.read_text(encoding="utf-8"))))
    elif len(args) == 2 and args[0] == "shards":
        counts = count(json.loads(Path(args[1]).read_text(encoding="utf-8")))
        total = sum(counts.values())
        print(shards(total))
        rows = ", ".join(f"`{crate}` {n}" for crate, n in sorted(counts.items(), key=lambda row: (-row[1], row[0])))
        print(f"Blocking tests: {total}, shards: {shards(total)}. {rows}", file=sys.stderr)
    elif len(args) == 2 and args[0] == "report":
        print(report(Path(args[1]).read_text(encoding="utf-8")))
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
