# SPDX-License-Identifier: MPL-2.0
"""Check that a PR retains every File layout from its trusted merge base."""

from pathlib import Path
import sys


def layouts(lines):
    result = {}
    for line in lines:
        row = line.partition("#")[0].split()
        if row:
            tag, version, digest = row
            key = int(tag, 16), int(version)
            if key in result:
                raise ValueError(f"duplicate File schema {tag}/{version}")
            result[key] = int(digest, 16)
    return result


if __name__ == "__main__":
    current = layouts(Path("schema.lock").read_text().splitlines())
    for key, digest in layouts(sys.stdin).items():
        if current.get(key) != digest:
            sys.exit(f"removed or changed released File schema {key}")
