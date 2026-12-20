#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Run the C ABI oracle and the H0 and H1 dynamic-core gates.

Optional TOP_LIBRETRO_HEADER_CACHE points to an offline cache with
stable/libretro.h and dev/libretro.h. Both bytestrings are verified before
being copied to the private test tree. A bad or missing cache entry fails.
"""
import hashlib
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
PINS = {
    "stable": (
        "RetroArch/69a4f0ea1e8aaf442ae4858f2e7f2b31a1776576/libretro-common/include",
        "bd3398d29c3763d18617087020ff56b5450a48a63123403a4b674f8e79947acb",
    ),
    "dev": (
        "libretro-common/ae22debd425c33fe355ac2e51d9a140d7e8b3fa6/include",
        "469b0fbe2919ca9f5372b48a94ff8af51f70ee00c364798ec70670ecf6b7f9da",
    ),
}
PREFIX = "RETRO_ENVIRONMENT_"
FLAGS = {PREFIX + "EXPERIMENTAL", PREFIX + "PRIVATE"}


def run(args, *, capture=False, env=None):
    completed = subprocess.run(
        args, check=True, cwd=ROOT, text=True, stdout=subprocess.PIPE if capture else None,
        env=env,
    )
    return completed.stdout


def get_header(pin, directory):
    path, expected = PINS[pin]
    cache = os.getenv("TOP_LIBRETRO_HEADER_CACHE")
    if cache:
        data = (Path(cache) / pin / "libretro.h").read_bytes()
    else:
        url = f"https://raw.githubusercontent.com/libretro/{path}/libretro.h"
        with urllib.request.urlopen(url, timeout=30) as response:
            data = response.read()
    actual = hashlib.sha256(data).hexdigest()
    if actual != expected:
        raise ValueError(f"{pin} libretro.h SHA-256: got {actual}, expected {expected}")
    directory.mkdir()
    (directory / "libretro.h").write_bytes(data)


def values(output):
    rows = {}
    for line in output.splitlines():
        key, value = line.split(maxsplit=1)
        if key in rows:
            raise ValueError(f"duplicate fixture row: {key}")
        rows[key] = value
    return rows


def c_values(cc, directory):
    macros = run(
        [*cc, "-dM", "-E", "-x", "c", "-include", directory / "libretro.h", os.devnull],
        capture=True,
    )
    commands = set(re.findall(r"^#define (RETRO_ENVIRONMENT_\w+)\s", macros, re.M)) - FLAGS
    (directory / "environment.inc").write_text(
        "".join(f"VALUE({name});\n" for name in sorted(commands)), encoding="ascii"
    )
    program = directory / "abi-fixture"
    run([
        *cc, "-std=c11", "-Wall", "-Wextra", "-Werror", "-I", directory,
        "-I", ROOT / "crates/top-libretro/include",
        ROOT / "crates/top-libretro-abi/tests/abi_fixture.c", "-o", program,
    ])
    return values(run([program], capture=True))


def compare_abi(cc, tree):
    rust = values(run(
        ["cargo", "run", "--quiet", "--locked", "-p", "top-libretro-abi", "--example", "abi_values"],
        capture=True,
    ))
    abi_keys = {key for key in rust if not key.startswith(PREFIX)} | FLAGS
    measured = set()
    for pin in PINS:
        c = c_values(cc, tree / pin)
        missing = abi_keys - c.keys()
        errors = [f"missing C row {key}" for key in sorted(missing)]
        errors.extend(
            f"{key}: C {value}, Rust {rust.get(key, 'unclassified')}"
            for key, value in sorted(c.items()) if rust.get(key) != value
        )
        if errors:
            raise ValueError(f"{pin} ABI mismatch\n" + "\n".join(errors))
        measured.update(c)
        print(f"{pin}: matched {len(c)} C ABI rows", flush=True)
    if measured != rust.keys():
        raise ValueError(f"Rust rows absent from both headers: {sorted(rust.keys() - measured)}")


def host_gate(cc, tree):
    suffix, flag = (".dylib", "-dynamiclib") if sys.platform == "darwin" else (".so", "-shared")
    first = tree / f"pattern{suffix}"
    second = tree / f"pattern-second{suffix}"
    run([
        *cc, "-std=c11", "-Wall", "-Wextra", "-Werror", "-fPIC", flag,
        "-I", tree / "stable", ROOT / "crates/top-libretro-host/tests/pattern_core.c",
        "-o", first,
    ])
    shutil.copyfile(first, second)
    run(
        ["cargo", "test", "--locked", "-p", "top-libretro-host", "--test", "h0", "--", "--ignored"],
        env={**os.environ, "TOP_F5_CORE": str(first), "TOP_F5_SECOND_CORE": str(second)},
    )
    h1 = tree / f"h1{suffix}"
    run([
        *cc, "-std=c11", "-Wall", "-Wextra", "-Werror", "-fPIC", flag,
        "-I", tree / "stable", ROOT / "crates/top-libretro-host/tests/h1_core.c",
        "-o", h1,
    ])
    run(
        ["cargo", "test", "--locked", "-p", "top-libretro-host", "--test", "h1", "--", "--ignored"],
        env={**os.environ, "TOP_H1_CORE": str(h1)},
    )


def main():
    cc = shlex.split(os.environ.get("CC", "cc"))
    with tempfile.TemporaryDirectory(prefix="top-libretro-") as directory:
        tree = Path(directory)
        for pin in PINS:
            get_header(pin, tree / pin)
        compare_abi(cc, tree)
        host_gate(cc, tree)


if __name__ == "__main__":
    main()
