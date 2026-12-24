#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Capture instruction traces of the MCS-48 processor from MAME.

The host machine is the Odyssey2, whose firmware and cartridge are replaced
by pseudo-random programs made here. Every byte of both images is the opcode
of an instruction whose result depends only on the processor: a jump may
land anywhere. Left out are the undefined opcodes, MOVX, JNI, the T0 and T1
tests, and the timer and interrupt instructions, because their results
depend on the console, or on timer behaviour in which MAME is known to
differ from the hardware (crates/top-mcs48/src/lib.rs, note 8).

usage: mcs48_oracle.py --out DIR [--first SEED] [--count N] [--jobs N] [--mame PATH]

One file per seed, DIR/mcs48-<seed>.bin:

  offset  bytes
  0       0x400  internal ROM
  0x400   0x800  cartridge: $400-$7FF and $800-$BFF, mirrored at $C00-$FFF
  0xc00   74*n   the state before each instruction: PC (little endian), A,
                 stack pointer, port 1 latch, port 2 latch, machine cycles
                 since reset (little endian, 32 bits), internal RAM (64)

The flags are not in the record: MAME has no debugger symbol for them. They
show in the results of later instructions and in the saved words of the
stack.

Compare with:

  MCS48_ORACLE=DIR cargo test -p top-mcs48 --test reference_trace \\
      -- --ignored

MAME opens no window: the debugger, video and sound outputs are off.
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

LUA = Path(__file__).resolve().parent / "mcs48_oracle.lua"
UNDEFINED = {
    0x01, 0x06, 0x0B, 0x22, 0x33, 0x38, 0x3B, 0x63, 0x66, 0x73, 0x82, 0x87, 0x8B,
    0x9B, 0xA2, 0xA6, 0xB7, 0xC0, 0xC1, 0xC2, 0xC3, 0xD6, 0xE0, 0xE1, 0xE2, 0xF3,
}
OUTSIDE = {
    0x80, 0x81, 0x90, 0x91,              # MOVX
    0x86, 0x26, 0x36, 0x46, 0x56,        # JNI, JNT0, JT0, JNT1, JT1
    0x75,                                # ENT0 CLK
    0x05, 0x15, 0x25, 0x35,              # interrupt enables
    0x45, 0x55, 0x65, 0x16, 0x42, 0x62,  # timer
}
RECORD = 74
ALLOWED = sorted(set(range(256)) - UNDEFINED - OUTSIDE)


def capture(mame, seed, work, out):
    rng = random.Random(seed)
    firmware = bytes(rng.choices(ALLOWED, k=0x400))
    cartridge = bytes(rng.choices(ALLOWED, k=0x800))
    for name in ("odyssey2", "videopac"):
        (work / "roms" / name).mkdir(parents=True, exist_ok=True)
        (work / "roms" / name / "o2bios.rom").write_bytes(firmware)
    for name in ("i8244", "i8245"):
        (work / "roms" / name).mkdir(parents=True, exist_ok=True)
        (work / "roms" / name / f"charset_{name}.bin").write_bytes(bytes(0x200))
    (work / "cart.bin").write_bytes(cartridge)
    trace = work / "cpu.trace"
    trace.unlink(missing_ok=True)
    env = {k: v for k, v in os.environ.items() if k not in ("DISPLAY", "WAYLAND_DISPLAY")}
    env.update(SDL_VIDEODRIVER="dummy", ORACLE_OUT=str(work))
    log = subprocess.run(
        [mame, "odyssey2", "-rompath", str(work / "roms"), "-homepath", str(work),
         "-cfg_directory", str(work), "-nvram_directory", str(work),
         "-cart", str(work / "cart.bin"), "-debug", "-debugger", "none",
         "-video", "none", "-sound", "none", "-nothrottle", "-skip_gameinfo",
         "-seconds_to_run", "5", "-autoboot_delay", "0", "-autoboot_script", str(LUA)],
        env=env, cwd=work, capture_output=True, text=True, timeout=120, check=False)
    records = bytearray()
    start = None
    if trace.exists():
        for line in trace.read_text().splitlines():
            if not line.startswith("T "):
                continue
            fields = line.split()[1:]
            if len(fields) != 7 or len(fields[6]) != 128:
                break
            pc, *registers, cycles = (int(field, 16) for field in fields[:6])
            start = cycles if start is None else start
            records += pc.to_bytes(2, "little") + bytes(registers)
            records += (cycles - start).to_bytes(4, "little") + bytes.fromhex(fields[6])
    if not records:
        sys.exit(f"seed {seed}: MAME wrote no trace\n{log.stdout}{log.stderr}")
    (out / f"mcs48-{seed}.bin").write_bytes(firmware + cartridge + records)
    return len(records) // RECORD


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--first", type=int, default=0)
    parser.add_argument("--count", type=int, default=64)
    parser.add_argument("--jobs", type=int, default=4, help="MAME processes at once")
    parser.add_argument("--mame", default=shutil.which("mame") or "mame")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)

    def run(seed):
        with tempfile.TemporaryDirectory() as work:
            count = capture(args.mame, seed, Path(work).resolve(), args.out.resolve())
        return f"seed {seed}: {count} instructions"

    seeds = range(args.first, args.first + args.count)
    with ThreadPoolExecutor(args.jobs) as pool:
        for line in pool.map(run, seeds):
            print(line)


if __name__ == "__main__":
    main()
