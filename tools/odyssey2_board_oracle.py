#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Capture instruction traces of the whole Odyssey2 board from MAME.

The firmware and the cartridge are pseudo-random programs made here. They
change both port latches and, with every setting of them, read and write
external data addresses, read the joystick bus and the keyboard pins, and
read cartridge bytes through a routine at the end of every cartridge page.
Keys and joystick contacts chosen by the seed are held down.

Left out, because they depend on where the beam is and MAME's scan lines are
half a pixel clock longer than the real ones: reads of the video chip's
status, collision and beam registers, T1, the timer and interrupts.

usage: odyssey2_board_oracle.py --out DIR [--first SEED] [--count N]
           [--jobs N] [--mame PATH]

The seed chooses the console and the cartridge board. One file per seed,
DIR/<console>-<board>-<length>-<seed>.bin:

  offset  bytes
  0       6      keys held, one byte per keyboard row
  6       2      contacts closed on the left and right joystick
  8       4      length L of the cartridge, little endian
  12      0x400  firmware
  0x40c   L      cartridge
  ...     74*n   the state before each instruction, as described in
                 tools/mcs48_oracle.py

Compare with:

  ODYSSEY2_BOARD_ORACLE=DIR cargo test -p top-machine-odyssey2 \\
      --test reference_board -- --ignored

MAME opens no window: the debugger, video and sound outputs are off.
"""
import argparse
import hashlib
import os
import random
import shutil
import subprocess
import sys
import tempfile
import zlib
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

LUA = Path(__file__).resolve().parent / "odyssey2_board_oracle.lua"
CONSOLES = {"odyssey2": "o2bios.rom", "videopac": "o2bios.rom", "videopacf": "c52.rom"}
# Board name in MAME and the dump lengths it takes.
BOARDS = [
    ("o2_rom", 0x800), ("o2_rom", 0x1000), ("o2_rom", 0x2000),
    ("o2_ktaa", 0xC00), ("o2_ktaa", 0x1800), ("o2_ktaa", 0x3000),
    ("o2_ktaa", 0x1000), ("o2_ktaa", 0x2000), ("o2_ktaa", 0x4000),
    ("o2_rally", 0x2000), ("o2_rally", 0x3000), ("o2_rally", 0x4000), ("o2_4in1", 0x1000),
]
# Where the held keys may be: positions 10 and 11 have no key.
KEYS = [code for code in range(48) if code not in (10, 11)]
VIDEO_N, RAM_N, COPY = 0x08, 0x10, 0x40
BEAM = {0xA1, 0xA2, 0xA4, 0xA5}
BEAM |= {address + 0x10 for address in BEAM}
# The keys arrive with the second frame. This takes 20,600 machine cycles, and
# two frames of a PAL console take 14,300.
DELAY = [0xBF, 40, 0xBE, 0x00, 0xEE, 0x14, 0xEF, 0x12]
START = 0x10
# MOVP A,@A; RET. In the last bytes of each cartridge page.
READER = bytes([0xA3, 0x83])
READER_AT = 0xFD


class Program:
    """A straight run of random board accesses."""

    def __init__(self, rng):
        self.rng = rng
        self.code = bytearray(DELAY)
        self.p1 = 0xFF

    def port1(self):
        value = self.rng.randrange(256)
        how = self.rng.randrange(4)
        if how == 0:
            self.p1 &= value
            self.code += bytes([0x99, value])
        elif how == 1:
            self.p1 |= value
            self.code += bytes([0x89, value])
        else:
            self.p1 = value
            self.code += bytes([0x23, value, 0x39])

    def port2(self):
        value = self.rng.randrange(256)
        self.code += self.rng.choice((b"\x23%c\x3a", b"\x9a%c", b"\x8a%c")) % value

    def read(self):
        address = self.rng.randrange(256)
        if self.p1 & (VIDEO_N | COPY) == 0 and address in BEAM:
            address ^= 0x80
        self.code += bytes([0xB8, address, 0x80])

    def write(self):
        address, value = self.rng.randrange(256), self.rng.randrange(256)
        self.code += bytes([0xB9, address, 0x23, value, 0x91])
        # Reads it back, unless the beam would answer.
        if self.p1 & (VIDEO_N | COPY) or address not in BEAM:
            self.code += bytes([0x81])

    def cartridge(self):
        page = self.rng.randrange(4, 16)
        self.code += bytes([
            0xF5 if page & 8 else 0xE5, 0x23, self.rng.randrange(256),
            0x14 | (page & 7) << 5, READER_AT])

    def build(self):
        steps = [self.port1, self.port2, self.read, self.write, self.write, self.cartridge,
                 lambda: self.code.extend([0x08]),   # INS A,BUS
                 lambda: self.code.extend([0x09]),   # IN A,P1
                 lambda: self.code.extend([0x0A])]   # IN A,P2
        image = bytearray(0x400)
        image[0:2] = bytes([0x04, START])
        while len(self.code) < 0x3D0 - START:
            self.rng.choice(steps)()
        # All of the external RAM, then a loop.
        at = START + len(self.code)
        self.code += bytes([0x23, 0xEF, 0x39, 0xB8, 0x7F])
        loop = START + len(self.code)
        self.code += bytes([0x80, 0xE8, loop & 0xFF])
        assert at >> 8 == loop >> 8 == 3
        halt = START + len(self.code)
        self.code += bytes([0x04 | (halt >> 8) << 5, halt & 0xFF])
        image[START:START + len(self.code)] = self.code
        return bytes(image), halt


def reference_dump(slot, cartridge):
    """The dump as MAME wants it: the latched board only in powers of two.

    The 12 KiB board has a 4 KiB part that ignores A12 and an 8 KiB part, so
    16 KiB with the first part twice is the same board.
    """
    if slot == "o2_rally" and len(cartridge) == 0x3000:
        return cartridge[:0x1000] + cartridge
    return cartridge


def software_list(slot, cartridge):
    """A list with the one cartridge, which is how MAME is told its board."""
    size = len(cartridge)
    return f"""<?xml version="1.0"?>
<!DOCTYPE softwarelist SYSTEM "softwarelist.dtd">
<softwarelist name="videopac" description="TopEmu board oracle">
  <software name="oracle"><description>Oracle</description><year>2026</year>
    <publisher>TopEmu</publisher><part name="cart" interface="odyssey_cart">
      <feature name="slot" value="{slot}"/>
      <dataarea name="rom" size="{size}"><rom name="cart.bin" size="{size}"
        crc="{zlib.crc32(cartridge):08x}" sha1="{hashlib.sha1(cartridge).hexdigest()}"
        offset="0"/></dataarea></part></software>
</softwarelist>
"""


def records(trace, halt):
    """The trace as records, up to the loop at the end."""
    out = bytearray()
    start = None
    for line in trace.read_text().splitlines():
        if not line.startswith("T "):
            continue
        fields = line.split()[1:]
        if len(fields) != 7 or len(fields[6]) != 128:
            break
        pc, *registers, cycles = (int(field, 16) for field in fields[:6])
        start = cycles if start is None else start
        out += pc.to_bytes(2, "little") + bytes(registers)
        out += (cycles - start).to_bytes(4, "little") + bytes.fromhex(fields[6])
        if pc == halt:
            return out
    sys.exit("the program did not finish")


def capture(mame, seed, work, out):
    rng = random.Random(seed)
    # Every console meets every board.
    console = list(CONSOLES)[seed // len(BOARDS) % len(CONSOLES)]
    slot, size = BOARDS[seed % len(BOARDS)]
    cartridge = bytearray(rng.randbytes(size))
    for page in range(0, size, 0x100):
        cartridge[page + READER_AT:page + READER_AT + len(READER)] = READER
    cartridge = bytes(cartridge)
    keys = [0] * 6
    for code in rng.sample(KEYS, rng.randrange(1, 8)):
        keys[code // 8] |= 1 << code % 8
    sticks = [rng.randrange(0x20), rng.randrange(0x20)]
    firmware, halt = Program(rng).build()

    for name in ("odyssey2", "videopac", "videopacf"):
        (work / "roms" / name).mkdir(parents=True, exist_ok=True)
        (work / "roms" / name / CONSOLES[name]).write_bytes(firmware)
    for name in ("i8244", "i8245"):
        (work / "roms" / name).mkdir(parents=True, exist_ok=True)
        (work / "roms" / name / f"charset_{name}.bin").write_bytes(bytes(0x200))
    (work / "roms" / "videopac" / "oracle").mkdir()
    (work / "roms" / "videopac" / "oracle" / "cart.bin").write_bytes(
        reference_dump(slot, cartridge))
    (work / "hash").mkdir()
    (work / "hash" / "videopac.xml").write_text(software_list(
        slot, reference_dump(slot, cartridge)))
    trace = work / "cpu.trace"
    env = {k: v for k, v in os.environ.items() if k not in ("DISPLAY", "WAYLAND_DISPLAY")}
    env.update(SDL_VIDEODRIVER="dummy", ORACLE_OUT=str(work),
               ORACLE_HELD=" ".join(str(value) for value in keys + sticks))
    log = subprocess.run(
        [mame, console, "oracle", "-rompath", str(work / "roms"), "-homepath", str(work),
         "-hashpath", str(work / "hash"), "-cfg_directory", str(work),
         "-nvram_directory", str(work), "-debug", "-debugger", "none",
         "-video", "none", "-sound", "none", "-nothrottle", "-skip_gameinfo",
         "-seconds_to_run", "5", "-autoboot_delay", "0", "-autoboot_script", str(LUA)],
        env=env, cwd=work, capture_output=True, text=True, timeout=120, check=False)
    if not trace.exists():
        sys.exit(f"seed {seed}: MAME wrote no trace\n{log.stdout}{log.stderr}")
    state = records(trace, halt)
    name = f"{console}-{slot}-{size:04x}-{seed}"
    (out / f"{name}.bin").write_bytes(
        bytes(keys + sticks) + size.to_bytes(4, "little") + firmware + cartridge + state)
    return f"{name}: {len(state) // 74} instructions"


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--first", type=int, default=0)
    parser.add_argument("--count", type=int, default=3 * len(BOARDS))
    parser.add_argument("--jobs", type=int, default=4, help="MAME processes at once")
    parser.add_argument("--mame", default=shutil.which("mame") or "mame")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)

    def run(seed):
        with tempfile.TemporaryDirectory() as work:
            return capture(args.mame, seed, Path(work).resolve(), args.out.resolve())

    with ThreadPoolExecutor(args.jobs) as pool:
        for line in pool.map(run, range(args.first, args.first + args.count)):
            print(line)


if __name__ == "__main__":
    main()
