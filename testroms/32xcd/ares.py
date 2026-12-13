#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Capture C4.2 on the pinned headless interpreter. Linux x86-64, GCC, GDB."""
import os
from pathlib import Path
import subprocess
import sys

PIN = "f14ca4059b788e1f8e57ccafa98d70b0bdfcb558"


def capture():
    checkout, binary, root = map(Path.resolve, map(Path, sys.argv[1:4]))
    revision = subprocess.check_output(["git", "-C", checkout, "rev-parse", "HEAD"], text=True)
    if revision.strip() != PIN:
        raise ValueError(f"expected archived ares reference {PIN}")
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(checkout / "skills/sega32x-emulator/scripts"))
    from ares_client import Ares
    subprocess.run(["sha1sum", "-c", Path(__file__).with_name("SHA1SUMS").resolve()],
                   cwd=root, check=True)
    os.environ.update(C4_DAEMON=str(binary), C4_IMAGES=str(root), TMPDIR=str(root),
                      PYTHONDONTWRITEBYTECODE="1")
    for case in sys.argv[4:] or ["same", "blocked", "hold", "line", "early", "tie", "late"]:
        trace = root / case / "ares.trace"
        os.environ["C4_TRACE"] = str(trace)
        with Ares(daemon=str(Path(__file__).resolve())) as ares:
            ares.load_rom(str(trace.with_name("pure-disc.cue")), system="32xcd",
                          bios=str(root / "doubles/cd-bios.bin"))
            # A live SH breakpoint disables recompilation for both CPUs.
            ares.tool("breakpoint.create", cpu="sh2-master", address=0x0603fffe)
            result = ares.tool("run.step_frames", frames=25)
            assert result["breakpoint_hit"] is None
        rows = [line.split() for line in trace.read_text().splitlines()]
        assert rows[-1] == ["cut", "24", "20516580", "50415353"], case
        for kind in ("stage", "read", "push", "pop", "store"):
            words = [int(r[4], 16) for r in rows if r[0] == kind]
            assert words == [0x8123 + i * 0x101 for i in range(32)], (case, kind, words)
        assert [r[4] for r in rows if r[0] == "comm"][-4:] == ["13e7", "a550", "8123", "444d"]
        pops = [r for r in rows if r[0] == "pop"]
        assert [r[5] for r in pops[:5]] == ["4", "3", "2", "1", "1"]
        assert all(r[3] == "3" and r[9:] == ["1", str(32-i), "0"]
                   for i, r in enumerate(pops))
        done = next(r for r in rows if r[0] == "comm" and r[2] == "402a")
        assert done[9:] == ["0", "0", "1"]
        command = next(r for r in rows if r[0] == "command")
        assert 0 < int(done[1]) * 7 - int(command[1]) * 21 < 100_000
        print(case, trace)


if "gdb" not in sys.modules:
    if "C4_DAEMON" in os.environ:
        # Keep the daemon's JSON stream independent of GDB console messages.
        os.dup2(1, 3)
        os.dup2(2, 1)
        os.execvp("gdb", ["gdb", "-nx", "-q", "-batch", "-ex", "set debuginfod enabled off",
                         "-ex", "set disable-randomization off", "-ex", f"source {__file__}",
                         "-ex", "run >&3", os.environ["C4_DAEMON"]])
    capture()
    sys.exit()

# The rest runs in GDB. Use debug symbols only, with no reference source.
import gdb

output = open(os.environ["C4_TRACE"], "w", buffering=1)
clocks = ("cpu", "mcd", "m32x.shm", "vdp", "m32x.shs")
base = 0


def value(name):
    return int(gdb.parse_and_eval("ares::MegaDrive::" + name))


def register(name):
    return int(gdb.parse_and_eval("$" + name))


def ticks(index):
    raw = value(clocks[index] + "._clock") + base - origins[index]
    count, remainder = divmod(raw, scales[index])
    assert remainder == 0
    return count


class Field(gdb.Breakpoint):
    cut = 0

    def stop(self):
        global base, origins, scales
        raw = [value(name + "._clock") for name in clocks]
        if not self.cut:
            origins = raw
            scales = [value(name + "._scalar") for name in clocks]
            assert value("cpu.minCyclesBetweenSyncs") == 10
            # The MCP firmware option covers CD only. Install and verify the
            # other three doubles as native words before first execution.
            for target, name in (("vectors", "x32-vectors"), ("shm.bootROM", "sh-master"),
                                 ("shs.bootROM", "sh-slave")):
                key = "m32x." + target + ".self."
                image = (Path(os.environ["C4_IMAGES"]) / "doubles" / (name + ".bin")).read_bytes()
                assert len(image) == 2 * value(key + "size")
                data = bytearray(image)
                data[::2], data[1::2] = image[1::2], image[::2]
                address = value(key + "data")
                machine = gdb.selected_inferior()
                machine.write_memory(address, data)
                assert machine.read_memory(address, len(data)).tobytes() == data
            Port("MCD::writeExternalIO")
        # Undo a common rebase. Main and Sub have coprime scalar periods.
        # Solve the two clock congruences, verifying with SH and VDP too.
        a, b = scales[:2]
        x, y = (raw[i] - origins[i] for i in range(2))
        base = ((x-y) * pow(a, -1, b) % b) * a - x
        for i in range(len(clocks)):
            ticks(i)
        mark = value("cpu.ram.self.data[0].data") << 16 | value("cpu.ram.self.data[1].data")
        print("cut", self.cut, ticks(3), f"{mark:08x}", file=output)
        self.cut += 1
        return False


class Port(gdb.Breakpoint):
    active = False
    depth = 0

    def __init__(self, symbol):
        address = int(gdb.parse_and_eval("&'ares::MegaDrive::" + symbol + "'"))
        super().__init__(f"*{address}", internal=True)
        self.port = symbol

    def stop(self):
        # SysV ABI at entry, before a compiler can reuse argument registers.
        addr = register("rcx") & 0xffffff
        data = register("r8") & 0xffff
        lanes = (register("rsi") & 1) * 2 + (register("rdx") & 1)
        if not Port.active:
            if addr != 0xa12010 or data != 0x1234:
                return False
            Port.active = True
            for symbol in ("MCD::readExternalIO", "MCD::writeIO", "MCD::readIO", "MCD::write",
                           "MCD::readExternal", "MCD::Timer::clock", "M32X::readInternalIO",
                           "M32X::writeInternalIO", "M32X::writeInternal", "M32X::writeExternalIO"):
                Port(symbol)
        kind = {
            ("MCD::writeExternalIO", 0xa12010): "command",
            ("MCD::writeExternalIO", 0xa12002): "dmna",
            ("MCD::readIO", 0xff8010): "accept",
            ("MCD::writeIO", 0xff8002): "ret",
            ("MCD::writeIO", 0xff8020): "publish",
            ("MCD::writeIO", 0xff8030): "arm",
            ("MCD::readExternalIO", 0xa12020): "poll",
            ("MCD::readExternalIO", 0xa15110): "count",
            ("M32X::readInternalIO", 0x4012): "pop",
            ("M32X::writeExternalIO", 0xa15112): "push",
        }.get((self.port, addr))
        if self.port == "MCD::write" and 0x80000 <= addr < 0x80040:
            kind = "stage"  # request, potentially stalled
        if self.port == "MCD::readExternal" and 0x200000 <= addr < 0x200040:
            kind = "read"
            data = value(f"mcd.wram.self.data[{(addr-0x200000)//2}].data")
        if self.port == "M32X::writeInternal" and 0x2100 <= addr < 0x2140:
            kind = "store"
        if self.port == "M32X::writeInternalIO" and 0x4020 <= addr <= 0x402e:
            kind = "comm"
        if self.port == "MCD::Timer::clock":
            kind, addr, lanes, data = "timer", 0, 0, 0
        if not kind:
            return False
        if kind in ("poll", "accept"):
            box = "status" if kind == "poll" else "command"
            data = value(f"mcd.communication.{box}[0].data")
        if kind == "pop":
            index = value("m32x.dreq.fifo._read") % 8
            data = value(f"m32x.dreq.fifo._data[{index}].data")
        clock = 2 if kind in ("pop", "store", "comm") else int(
            kind in ("stage", "accept", "ret", "publish", "arm", "timer"))
        if kind == "comm" and addr == 0x402e:
            clock = 4  # slave entry marker
        state = [value(k + ".data") for k in ("mcd.io.wramSwitch", "mcd.timer.counter",
                 "mcd.timer.irq.pending", "m32x.shm.dmac.dreq[0]", "m32x.shm.dmac.tcr[0]",
                 "m32x.shm.dmac.chcr[0].te")]
        print(kind, ticks(clock), f"{addr:x}", lanes, f"{data:04x}", Port.depth, *state, file=output)
        Port.depth += (kind == "push") - (kind == "pop")
        if kind == "comm" and addr == 0x402a:
            for bp in gdb.breakpoints():
                if isinstance(bp, Port):
                    bp.enabled = False
        return False


Field("ares::MegaDrive::System::run", internal=True)
