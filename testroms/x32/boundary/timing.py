#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Check or print the independently observed timing vectors for one engine."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import subprocess
from verify import HERE, MODES, read, same, system_resources

CASES = dict(ways=2, code=2, patch=2, restart=2, pipeline=2, charge=20, block=2)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("oracle", type=Path)
    parser.add_argument("images", type=Path)
    parser.add_argument("mode", choices=MODES)
    parser.add_argument("--print", action="store_true", dest="show")
    args = parser.parse_args()
    manifest = read("movies.json")

    def capture(name):
        case = args.images / name
        process = subprocess.run(
            [args.oracle, case / "probe.32x", args.mode, "5", "/dev/null", case],
            text=True, capture_output=True, check=True, timeout=90,
        )
        system_resources(process.stderr, manifest["resource_fnv64"])
        [words] = [row.split()[1:] for row in process.stdout.splitlines()
                   if row.startswith("result ")]
        same(name + " size", len(words), 9)
        same(name + " completion", int(words[-1]), 0x5a)
        return " ".join([name, *words])

    jobs = [f"{case}-{i}" for case, n in CASES.items() for i in range(n)]
    with ThreadPoolExecutor(2) as pool:
        rows = [f'# {manifest["reference"]} {args.mode}', *pool.map(capture, jobs)]
    if args.show:
        print(*rows, sep="\n")
    else:
        expected = (HERE / f"timing-{args.mode}.txt").read_text().splitlines()
        for row, frozen in zip(rows, expected, strict=True):
            same(args.mode, row, frozen)
        print(f"{len(jobs)} {args.mode} timing vectors matched")


if __name__ == "__main__":
    main()
