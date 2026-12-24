#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Capture reference pictures of the Intel 8244/8245 from MAME.

The console runs a small firmware image made here, not the original one: it
copies a table of pseudo-random register values to the video chip, enables
the objects, and then waits for whole frames. The character ROM is random
data too, so no copyrighted image is needed or produced. MAME warns about the
checksums of both and runs.

usage: odyssey2_oracle.py --out DIR [--machine odyssey2|videopac|videopacf]
           [--first SEED] [--count N] [--jobs N] [--mame PATH]

One file per seed, DIR/<machine>-<seed>.bin:

  offset  bytes
  0       256    value written to each video register, in address order;
                 $A0 and its mirror hold 0
  256     1      control register, written last
  257     1      status bits seen during one frame (only b7 is comparable)
  258     1      collision register after one frame
  259     512    character ROM
  771     2+2    picture width in half dots and height in lines, little endian
  775     w*h    colour index of each half dot: b0 red, b1 green, b2 blue,
                 b3 bright
  775+w*h 0x400  the firmware image

Compare with:

  ODYSSEY2_ORACLE=DIR cargo test -p top-i8244 --test reference_frames \\
      -- --ignored
  ODYSSEY2_ORACLE=DIR cargo test -p top-machine-odyssey2 \\
      --test reference_board -- --ignored pictures

MAME opens no window: the video and sound outputs are off.
"""
import argparse
import os
import random
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

LUA = Path(__file__).resolve().parent / "odyssey2_oracle.lua"
CONTROL = 0xA0
STATUS = 0xA1
COLLISION = 0xA2
CONTROL_VALUES = [0x28, 0x68, 0xA8, 0xE8, 0x20, 0x08]


def registers(rng):
    """Register values that put most objects on the picture."""
    table = [rng.randrange(256) for _ in range(256)]
    for mirror in (0x00, 0x10):
        table[CONTROL + mirror] = 0
        table[0xAA + mirror] = 0
        # The table order would let a mirror overwrite the real register.
        for low in (0x2, 0x3):
            table[CONTROL + mirror + low] = table[CONTROL + low]
    for quad in range(0x40, 0x80, 0x10):
        for low in (0, 1):
            value = table[quad + low]
            for character in range(0, 0x10, 4):
                table[quad + character + low] = value
    if rng.randrange(2):
        # Pack the objects so that they meet each other.
        x, y = rng.randrange(20, 120), rng.randrange(20, 180)
        for address in range(0x00, 0x80, 4):
            is_quad = address >= 0x40
            vertical = (y + rng.randrange(24)) & 0xFF
            horizontal = (x + rng.randrange(24)) & 0xFF
            if is_quad and address & 0x0C:
                continue
            for character in range(0, 0x10 if is_quad else 4, 4):
                table[address + character] = vertical
                table[address + character + 1] = horizontal
    return table


def firmware(table, control):
    """1 KiB program for the console's processor."""
    code = []
    base = 0x10

    def wait_for_blank():
        # R0 = status; R2 collects the bits; loop until b3.
        code.extend([0xB8, STATUS])
        loop = base + len(code)
        code.extend([0x80, 0x4A, 0xAA, 0x53, 0x08, 0xC6, loop])

    # Port 1: video chip selected, everything else off, no extra luminance.
    code.extend([0x23, 0xB7, 0x39, 0xB8, 0x00])
    loop = base + len(code)
    # Copy page 3 to the video chip.
    code.extend([0xF8, 0xE3, 0x90, 0x18, 0xF8, 0x96, loop])
    code.extend([0xB8, CONTROL, 0x23, control, 0x90])
    for _ in range(2):
        wait_for_blank()
        # Forget what the partial frame collected.
        code.extend([0xB8, COLLISION, 0x80, 0xBA, 0x00])
    wait_for_blank()
    code.extend([0xB8, COLLISION, 0x80, 0xAB])
    # Leave the results in internal RAM: $20 status, $21 collision, $22 done.
    code.extend([0xB8, 0x20, 0xFA, 0xA0, 0x18, 0xFB, 0xA0, 0x18, 0xB0, 0x01])
    halt = base + len(code)
    code.extend([0x04, halt])
    image = bytearray(0x400)
    image[0:2] = bytes([0x04, base])
    image[base:base + len(code)] = bytes(code)
    image[0x300:0x400] = bytes(table)
    return bytes(image)


def capture(mame, machine, seed, work, out):
    rng = random.Random(seed)
    table = registers(rng)
    control = CONTROL_VALUES[seed % len(CONTROL_VALUES)]
    characters = bytes(rng.randrange(256) for _ in range(512))
    for name in ("odyssey2", "videopac", "videopacf", "i8244", "i8245"):
        (work / "roms" / name).mkdir(parents=True, exist_ok=True)
    program = firmware(table, control)
    for name in ("odyssey2", "videopac"):
        (work / "roms" / name / "o2bios.rom").write_bytes(program)
    (work / "roms" / "videopacf" / "c52.rom").write_bytes(program)
    for name in ("i8244", "i8245"):
        (work / "roms" / name / f"charset_{name}.bin").write_bytes(characters)
    (work / "cart.bin").write_bytes(bytes(0x800))
    for stale in ("meta.txt", "pixels.bin"):
        (work / stale).unlink(missing_ok=True)
    env = {k: v for k, v in os.environ.items() if k not in ("DISPLAY", "WAYLAND_DISPLAY")}
    env.update(SDL_VIDEODRIVER="dummy", ORACLE_OUT=str(work))
    log = subprocess.run(
        [mame, machine, "-rompath", str(work / "roms"), "-homepath", str(work),
         "-cfg_directory", str(work), "-nvram_directory", str(work),
         "-cart", str(work / "cart.bin"), "-video", "none", "-sound", "none",
         "-nothrottle", "-skip_gameinfo", "-seconds_to_run", "5",
         "-autoboot_delay", "0", "-autoboot_script", str(LUA)],
        env=env, cwd=work, capture_output=True, text=True, timeout=120, check=False)
    if not (work / "pixels.bin").exists():
        sys.exit(f"seed {seed}: MAME wrote no picture\n{log.stdout}{log.stderr}")
    meta = dict(line.split(" ", 1) for line in (work / "meta.txt").read_text().splitlines())
    if meta["done"] != "1":
        sys.exit(f"seed {seed}: the program did not finish")
    width, height = int(meta["width"]), int(meta["height"])
    pens = [int(pen, 16) for pen in meta["pens"].split()]
    if len(set(pens)) != 16:
        sys.exit(f"palette has equal colours: {meta['pens']}")
    index = {pen: number for number, pen in enumerate(pens)}
    raw = (work / "pixels.bin").read_bytes()
    picture = bytes(
        index[int.from_bytes(raw[at:at + 4], "little") & 0xFFFFFF]
        for at in range(0, width * height * 4, 4))
    name = out / f"{machine}-{seed}.bin"
    name.write_bytes(
        bytes(table) + bytes([control, int(meta["status"]), int(meta["collision"])])
        + characters + width.to_bytes(2, "little") + height.to_bytes(2, "little") + picture
        + program)
    return meta


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--machine", choices=("odyssey2", "videopac", "videopacf"),
                        default="odyssey2")
    parser.add_argument("--first", type=int, default=0)
    parser.add_argument("--count", type=int, default=24)
    parser.add_argument("--jobs", type=int, default=4, help="MAME processes at once")
    parser.add_argument("--mame", default=shutil.which("mame") or "mame")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)

    def run(seed):
        with tempfile.TemporaryDirectory() as work:
            meta = capture(args.mame, args.machine, seed, Path(work).resolve(), args.out.resolve())
        return (f"{args.machine} seed {seed}: status {int(meta['status']):#04x} "
                f"collision {int(meta['collision']):#04x} (MAME {meta['version']}, "
                f"{meta['width']}x{meta['height']})")

    seeds = range(args.first, args.first + args.count)
    with ThreadPoolExecutor(args.jobs) as pool:
        for line in pool.map(run, seeds):
            print(line)


if __name__ == "__main__":
    main()
