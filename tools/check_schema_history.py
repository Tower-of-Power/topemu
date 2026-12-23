# SPDX-License-Identifier: MPL-2.0
"""Run from the repository root to verify the File layouts and the stable
condition ids against a trusted Git revision. Both registers are append-only."""

import argparse
import json
from pathlib import Path
import re
import subprocess
import sys


def partition(path):
    return path.parent == Path("schemas") and not path.name.startswith(".") and path.suffix == ".lock"


def current():
    if Path("schema.lock").exists():
        raise ValueError("move legacy schema.lock rows to schemas/")
    for path in sorted(Path("schemas").iterdir()):
        if partition(path) and path.is_file() and not path.is_symlink():
            yield path, path.read_text(encoding="utf-8")


def git(*args):
    return subprocess.check_output(["git", *args], encoding="utf-8")


def historical(base):
    revision = git("rev-parse", "--verify", "--end-of-options", base + "^{commit}").strip()
    entries = git("ls-tree", "-z", revision, "--", "schema.lock", "schemas/")
    sources = {}
    for entry in entries.split("\0"):
        if not entry:
            continue
        metadata, name = entry.split("\t", 1)
        mode, _, oid = metadata.split()
        if mode in ("100644", "100755") and (name == "schema.lock" or partition(Path(name))):
            sources[name] = oid
    if "schema.lock" in sources and len(sources) > 1:
        raise ValueError("mixed legacy and partitioned schema history")
    for name, oid in sorted(sources.items()):
        yield name, git("cat-file", "blob", oid)


def layouts(sources):
    result = {}
    for path, contents in sources:
        for number, line in enumerate(contents.splitlines(), 1):
            if not line.strip() or line.lstrip().startswith("#"):
                continue
            row = re.fullmatch(r"\s*([0-9a-fA-F]{8})\s+([0-9]+)\s+([0-9a-fA-F]{16})\s*", line)
            if not row or int(row[2]) > 65535:
                raise ValueError(f"{path}:{number}: invalid schema row {line}")
            key = int(row[1], 16), int(row[2])
            if key in result:
                raise ValueError(f"{path}:{number}: duplicate File schema {row[1]}/{row[2]}")
            result[key] = int(row[3], 16)
    if not result:
        raise ValueError("no File schema rows found")
    return result


def condition_ids(path, contents):
    ids = json.loads(contents).get("condition_ids", {})
    if len(set(ids.values())) != len(ids):
        raise ValueError(f"{path}: duplicate condition id")
    return ids


def check_condition_ids(base):
    """A saved CPU latch holds the id (STATE-FILE-FORMAT.md section 4.1)."""
    for name in git("ls-tree", "-r", "-z", "--name-only", base, "--", "crates/").split("\0"):
        path = Path(name)
        if path.name != "microprogram.json":
            continue
        old = condition_ids(name, git("show", f"{base}:{name}"))
        if not old:
            continue
        new = condition_ids(name, path.read_text(encoding="utf-8")) if path.exists() else {}
        for condition, number in old.items():
            if new.get(condition) != number:
                raise ValueError(
                    f"{name}: condition_ids is append-only: {condition} must keep id {number}. "
                    "Keep a retired name and its id, and give a new condition an unused id"
                )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", required=True, help="trusted merge base or previous tip")
    args = parser.parse_args()
    try:
        registered = layouts(current())
        for key, digest in layouts(historical(args.base)).items():
            if registered.get(key) != digest:
                sys.exit(f"removed or changed released File schema {key[0]:08x}/{key[1]}")
        check_condition_ids(args.base)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
