# SPDX-License-Identifier: MPL-2.0
# Create Neo Geo memory blocks or import v2 evidence into one chosen block.
# @category TopEmu
# @runtime PyGhidra
"""Read neogeo.ghidra JSON as data. Never load a file named by the guest."""

import sys
from pathlib import Path

try:
    _HERE = Path(__file__).resolve().parent
except NameError:
    _HERE = Path(str(getSourceFile().getAbsolutePath())).parent  # noqa: F821
if str(_HERE) not in sys.path:
    sys.path.insert(0, str(_HERE))

import ghidra_import  # noqa: E402
import ghidra_recipe  # noqa: E402

FORM = ghidra_recipe.Format(
    title="Neo Geo Ghidra recipe",
    schema="topemu.neogeo.ghidra/1",
    boards=("aes", "mvs", "cd"),
    limits={"68000:BE:32:default": 1 << 24, "z80:LE:16:default": 1 << 16},
    optional=frozenset(
        ("bank", "generation", "segment", "writer", "edge", "request_label")
    ),
    max_bytes=256 * 1024,
)


def main():
    args = [str(arg) for arg in getScriptArgs()]  # noqa: F821
    if not args:
        file = askFile(FORM.title, "Create blocks")  # noqa: F821
        args = [str(file.getAbsolutePath())]
    host = ghidra_import.GhidraHost(currentProgram, ghidra_import._api())  # noqa: F821
    for line in ghidra_recipe.run(host, args, FORM):
        print(line)


if __name__ == "__main__":
    main()
