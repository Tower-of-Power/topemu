#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Run the assembled CD BIOS on a 68000 against a small drive model.

Needs the `unicorn` Python package. The model follows crates/top-butch/src/lib.rs
and covers the 68000 side of all 19 calls. The GPU interrupt handlers are
exercised on TopEmu's Jaguar core in crates/top-core.
"""

import struct
import sys
from collections import deque
from pathlib import Path

from unicorn import UC_ARCH_M68K, UC_HOOK_MEM_WRITE, UC_MODE_BIG_ENDIAN, Uc
from unicorn import m68k_const as m68k

NAMES = (
    "init mode ack jeri spin stop mute umute paus upaus read uread setup ptr "
    "osamp getoc initm initf switch"
).split()
CALLS = {name: 0x3000 + 6 * slot for slot, name in enumerate(NAMES)}
# Registers a call may change besides the condition codes.
USES = {
    "init": "a1 d0", "mode": "d1 d2", "ack": "d1", "jeri": "d1", "stop": "d1",
    "mute": "d1", "umute": "d1", "paus": "d1", "upaus": "d1", "read": "a2 d1",
    "uread": "d0", "ptr": "a0 a1", "initm": "a1 d0", "initf": "a1 d0",
    "switch": "d0 d1 a0",
}
REGISTERS = {
    **{f"d{n}": getattr(m68k, f"UC_M68K_REG_D{n}") for n in range(8)},
    **{f"a{n}": getattr(m68k, f"UC_M68K_REG_A{n}") for n in range(7)},
}
STACK, RETURN, BUTCH = 0x200000, 0x5000, 0xDFFF00
GPU_REG, GPU_RAM, JERRY = 0xF02000, 0xF03000, 0xF10000
G_FLAGS, GPU_VEC1, JINTCTRL = 0xF02100, 0xF03010, 0xF10020
ERR_FLAG, VARIANT, POINTER = 0x3E00, 0x3072, 0x3074
GOOD, BAD = 1, 0  # the sense of revision 4.05

# Sessions as (first track, [track starts], lead-out), times as (m, s, f).
GAME = [
    (1, [(0, 2, 0)], (0, 8, 0)),
    (2, [(2, 38, 0), (3, 0, 70), (10, 59, 74)], (12, 0, 1)),
]


class Drive:
    def __init__(self, disc):
        self.disc = disc
        self.sent = []
        self.replies = deque()
        self.fifo = deque()
        self.busy = 0
        self.enabled = False
        self.serial = 0
        self.butch = 0
        self.g_flags = 0
        self.jintctrl = 0
        self.on_command = None

    def command(self, word):
        self.sent.append(word)
        op, arg = word >> 8, word & 0xFF
        if self.on_command:
            self.on_command(self, word)
        disc = self.disc
        if op in (0x03, 0x14):
            if disc is None or arg >= len(disc):
                return [0x0408]
            first, starts, end = disc[arg]
            if op == 0x03:
                values = (first, first + len(starts) - 1, *end)
                return [(0x20 + n) << 8 | v for n, v in enumerate(values)] + [0x0400]
            return [
                (0x60 + n) << 8 | value
                for number, start in enumerate(starts, first)
                for n, value in enumerate((number, number, *start))
            ]
        if op in (0x10, 0x11):
            return []
        if op == 0x12:
            return [0x0100 if disc else 0x0402]
        if op == 0x18:
            return [0x0143 if disc else 0x0402]
        return {
            0x02: [0x0200], 0x04: [0x0400], 0x05: [0x0400],
            0x15: [0x1700 | arg], 0x51: [word], 0x70: [word],
        }.get(op, [0x0401])

    def read(self, _uc, offset, size, _data):
        offset -= BUTCH & 0xFFF
        if offset == 0 and size == 4:
            self.busy = max(0, self.busy - 1)
            ready = self.busy == 0
            status = (ready << 12) | ((ready and bool(self.replies)) << 13)
            return self.butch | status
        if offset == 2 and size == 1:
            self.busy = max(0, self.busy - 1)
            ready = self.busy == 0
            return (ready << 4) | ((ready and bool(self.replies)) << 5)
        if offset == 2 and size == 2:
            return self.butch & 0xFFFF
        if offset == 4 and size == 4:
            return 0x10000 if self.enabled else 0
        if offset == 0x0A and size == 2:
            if not self.replies:
                return 0
            self.busy = 3
            return self.replies.popleft()
        if offset == 0x12 and size == 2:
            return self.serial | (0x10 if self.fifo else 0)
        if offset == 0x13 and size == 1:
            return self.serial | (0x10 if self.fifo else 0)
        if offset in (0x24, 0x28) and size == 4:
            return self.fifo.popleft() if self.fifo else 0
        raise AssertionError(f"read of ${BUTCH + offset:06X}, {size} bytes")

    def write(self, _uc, offset, size, value, _data):
        offset -= BUTCH & 0xFFF
        if offset == 0x0A and size == 2:
            assert self.enabled, "command before CD_setup"
            assert self.busy == 0, "command while the last one is in transit"
            self.busy = 3
            self.replies.extend(self.command(value))
        elif offset in (4, 6) and size == 2:
            if offset == 4:
                self.enabled = bool(value & 1)
        elif offset == 0 and size == 4:
            self.butch = value & 0x001E_007F
        elif offset == 4 and size == 4:
            self.enabled = bool(value & 0x10000)
        elif offset in (0, 2) and size == 2:
            keep = 0xFFFF << 8 * offset
            self.butch = (self.butch & keep | value << 8 * (2 - offset)) & 0x001E_007F
        elif offset == 0x12 and size == 2:
            self.serial = value & 15
        else:
            raise AssertionError(f"write of ${BUTCH + offset:06X}, {size} bytes")

    def gpu_read(self, _uc, offset, size, _data):
        if offset == 0x100 and size == 4:
            return self.g_flags
        raise AssertionError(f"read of ${GPU_REG + offset:06X}, {size} bytes")

    def gpu_write(self, _uc, offset, size, value, _data):
        if offset == 0x100 and size == 4:
            self.g_flags = value
            return
        raise AssertionError(f"write of ${GPU_REG + offset:06X}, {size} bytes")

    def jerry_read(self, _uc, offset, size, _data):
        if offset == 0x20 and size == 2:
            return self.jintctrl & 0x3F
        raise AssertionError(f"read of ${JERRY + offset:06X}, {size} bytes")

    def jerry_write(self, _uc, offset, size, value, _data):
        if offset == 0x20 and size == 2:
            self.jintctrl = value
            return
        raise AssertionError(f"write of ${JERRY + offset:06X}, {size} bytes")


class Machine:
    def __init__(self, image, disc=GAME):
        self.drive = Drive(disc)
        self.failure = None
        self.uc = uc = Uc(UC_ARCH_M68K, UC_MODE_BIG_ENDIAN)
        uc.ctl_set_cpu_model(m68k.UC_CPU_M68K_M68000)
        uc.mem_map(0, STACK)
        uc.mem_map(GPU_RAM, 0x1000)
        uc.mmio_map(
            BUTCH & ~0xFFF, 0x1000,
            self.guard(self.drive.read), None, self.guard(self.drive.write), None,
        )
        uc.mmio_map(
            GPU_REG, 0x1000,
            self.guard(self.drive.gpu_read), None, self.guard(self.drive.gpu_write), None,
        )
        uc.mmio_map(
            JERRY, 0x1000,
            self.guard(self.drive.jerry_read), None, self.guard(self.drive.jerry_write), None,
        )
        uc.mem_write(0x3000, image)
        uc.mem_write(0x3E00, b"\xaa" * 8)
        uc.hook_add(UC_HOOK_MEM_WRITE, self.stored)
        self.end = 0x3000 + len(image)
        self.allowed = range(0)
        self.lowest = STACK

    def guard(self, action):
        def run(*arguments):
            try:
                return action(*arguments) or 0
            except AssertionError as error:
                self.failure = self.failure or error
                self.uc.emu_stop()
                return 0
        return run

    def stored(self, _uc, _access, address, size, _value, _data):
        if address >= STACK:
            return
        if address > STACK - 0x1000:
            self.lowest = min(self.lowest, address)
        elif not (
            0x3E00 <= address and address + size <= 0x3E08
            or 0x3072 <= address and address + size <= self.end
            or address in self.allowed
        ):
            self.failure = self.failure or AssertionError(f"store to ${address:06X}")

    def call(self, name, **inputs):
        self.lowest = STACK
        for index, (register, number) in enumerate(REGISTERS.items()):
            self.uc.reg_write(number, inputs.get(register, 0x5A00_1101 * (index + 1) & 0xFFFFFFFF))
        before = {r: self.uc.reg_read(n) for r, n in REGISTERS.items()}
        self.uc.reg_write(m68k.UC_M68K_REG_SR, 0x2700)
        self.uc.reg_write(m68k.UC_M68K_REG_A7, STACK - 4)
        self.uc.mem_write(STACK - 4, RETURN.to_bytes(4, "big"))
        self.uc.emu_start(CALLS[name], RETURN, count=20_000_000)
        if self.failure:
            raise self.failure
        assert self.uc.reg_read(m68k.UC_M68K_REG_PC) == RETURN, f"{name} did not return"
        assert self.uc.reg_read(m68k.UC_M68K_REG_A7) == STACK, f"{name} moved the stack"
        assert STACK - self.lowest <= 64, f"{name} used {STACK - self.lowest} bytes of stack"
        for register, number in REGISTERS.items():
            if register not in USES.get(name, "").split():
                assert self.uc.reg_read(number) == before[register], f"{name} changed {register}"

    def long(self, address):
        return int.from_bytes(self.uc.mem_read(address, 4), "big")

    def byte(self, address):
        return self.uc.mem_read(address, 1)[0]

    def flag(self):
        return int.from_bytes(self.uc.mem_read(ERR_FLAG, 2), "big")

    def sent(self):
        words, self.drive.sent = self.drive.sent, []
        return words


def frames(time):
    minutes, seconds, rest = time
    return (minutes * 60 + seconds) * 75 + rest


def directory(disc):
    """The 1024 bytes that the call list describes."""
    starts = [(start, session) for session, (_, tracks, _) in enumerate(disc) for start in tracks]
    end = disc[-1][2]
    out = bytearray([0, 0, disc[0][0], disc[0][0] + len(starts) - 1, len(disc), *end])
    for index, (start, session) in enumerate(starts):
        until = starts[index + 1][0] if index + 1 < len(starts) else end
        length = frames(until) - frames(start)
        out += bytes([
            disc[0][0] + index, *start, session,
            length // 4500, length // 75 % 60, length % 75,
        ])
    return bytes(out.ljust(1024, b"\0"))


def check(image):
    assert int.from_bytes(image[4:6], "big") == 0x0405
    assert 0x3072 < 0x3000 + len(image) <= 0x39F0

    def machine(disc=GAME):
        made = Machine(image, disc)
        made.call("setup")
        assert made.sent() == [0x7001]
        assert made.drive.serial == 1 and made.drive.butch == 0x180000
        return made

    m = machine()
    for d0, word in enumerate((0x1501, 0x1502, 0x1509, 0x150A)):
        m.call("mode", d0=0xFFFF0000 | d0)
        assert m.sent() == [word] and m.flag() == GOOD

    commands = {
        "stop": 0x0200, "mute": 0x5100, "umute": 0x51FF, "paus": 0x0400, "upaus": 0x0500,
        "spin": 0x1801,
    }
    for name, word in commands.items():
        for wait in (0, 1):
            m.call(name, d0=0xFFFF0000 | wait, d1=0x00010001)
            assert m.sent() == [word]
            assert len(m.drive.replies) == 1 - wait, name
            if not wait:
                m.call("ack")
            # The drive accepts a pause and a release with $0400.
            expected = BAD if name in ("paus", "upaus") else GOOD
            assert m.flag() == expected and not m.drive.replies

    for d0, word in enumerate((0x7001, 0x7002, 0x7003, 0x7003)):
        m.call("osamp", d0=0xFFFF0000 | d0)
        assert m.sent() == [word] and m.flag() == GOOD

    m.drive.serial = 0b1001
    m.call("jeri", d0=0xFFFF0100)
    assert m.drive.serial == 0b1111
    m.call("jeri", d0=0xFFFF0000)
    assert m.drive.serial == 0b1101
    m.call("uread")
    assert m.drive.serial == 0b1001
    assert m.drive.butch & 0xFFFF == 0

    m.call("read", d0=0x8002250C, a0=0x8000)
    assert m.sent() == [0x1002, 0x1125, 0x120C] and len(m.drive.replies) == 1
    m.call("ack")
    assert m.flag() == GOOD
    m.call("ptr")
    assert m.uc.reg_read(REGISTERS["a0"]) == 0x7FFC
    assert m.uc.reg_read(REGISTERS["a1"]) == 0
    # Data read before any init call fails cleanly.
    m.call("read", d0=0x0002250C, a0=0x8000)
    assert m.sent() == [] and m.flag() == BAD

    # CD_init, CD_initf, CD_initm install their vector, block and G_FLAGS enable.
    for name, block, expected_variant, header_len, max_len in (
        ("init", 0xF03100, 0x00, 12, 224),
        ("initf", 0xF03300, 0x01, 12, 216),
        ("initm", 0xF03500, 0xFF, 24, 336),
    ):
        m.drive.g_flags = 0x4000
        m.uc.mem_write(block, b"\x00" * max_len)
        m.call(name, a0=block)
        assert m.long(POINTER) == block
        assert m.byte(VARIANT) == expected_variant
        assert m.drive.g_flags == 0x4020  # bit 5 set, other bits preserved
        entry = block + header_len
        vec = bytes(m.uc.mem_read(GPU_VEC1, 12))
        assert vec == struct.pack(">HHHHHH", 0x981E, entry & 0xFFFF, entry >> 16, 0xD3C0, 0xE400, 0xE400)

    # Data read after CD_initm populates the GPU block, drains FIFO, arms Butch and Jerry.
    block = 0xF03500
    m.drive.fifo.extend([0x11112222, 0x33334444])
    m.call("read", d0=0x00022545, a0=0x80000, a1=0x81000, d1=0x41545249, d2=11)
    assert m.flag() == GOOD
    assert m.sent() == [0x1002, 0x1125, 0x1245]
    assert not m.drive.fifo
    assert m.drive.jintctrl == 0x0101
    assert m.drive.butch == 0x180021
    assert m.long(block + 0) == 0x7FFFC
    assert m.long(block + 4) == 0x81000
    assert m.long(block + 8) == 0
    assert m.long(block + 12) == 16
    assert m.long(block + 16) == 0x41545249
    assert m.long(block + 20) == 0xFFFFF7FF  # !(1 << 11)
    m.call("ptr")
    assert m.uc.reg_read(REGISTERS["a0"]) == 0x7FFFC
    assert m.uc.reg_read(REGISTERS["a1"]) == 0

    # Linear CD_initm read sets wrap_mask to $FFFFFFFF, and CD_ptr reads both fields.
    m.call("read", d0=0x00022545, a0=0x4000, a1=0x5000, d1=0x41545249, d2=0)
    assert m.long(block + 20) == 0xFFFFFFFF
    m.uc.mem_write(block + 0, (0x4100).to_bytes(4, "big"))
    m.uc.mem_write(block + 8, (0x4080).to_bytes(4, "big"))
    m.call("ptr")
    assert m.uc.reg_read(REGISTERS["a0"]) == 0x4100
    assert m.uc.reg_read(REGISTERS["a1"]) == 0x4080
    m.call("uread")
    assert m.drive.butch == 0x180000

    # A seek whose reply arrives after the program went on.
    m.call("read", d0=0x80000200, a0=0x8000)
    m.call("stop", d0=1)
    assert m.flag() == GOOD and not m.drive.replies

    m = machine(None)
    m.call("read", d0=0x80000200, a0=0x8000)
    m.call("ack")
    assert m.flag() == BAD

    music = [(1, [(0, 2, 0), (4, 0, 74)], (70, 30, 5))]
    full = [(1, [(n // 60, n % 60, n % 75) for n in range(2, 101)], (74, 0, 0))]
    for disc in (GAME, music, full):
        m = machine(disc)
        m.allowed = range(0x2C00, 0x3000)
        m.uc.mem_write(0x2C00, b"\xff" * 1024)
        m.call("getoc", a0=0x2C00)
        assert bytes(m.uc.mem_read(0x2C00, 1024)) == directory(disc)
        words = [op << 8 | n for n in range(len(disc)) for op in (0x03, 0x14)]
        assert m.sent() == [*words, 0x0300 | len(disc)]
        m.call("stop", d0=1)
        assert m.flag() == GOOD

    m = machine(None)
    m.allowed = range(0x2C00, 0x3000)
    m.call("getoc", a0=0x2C00)
    assert bytes(m.uc.mem_read(0x2C00, 1024)) == b"\xff\xff" + bytes(1022)

    # CD_switch: the old disc for two polls, no disc for three, then another.
    m = machine()
    m.allowed = range(0x2C00, 0x3000)
    polls = iter([GAME, GAME, None, None, None, music])

    def change(drive, word):
        if word == 0x1800:
            drive.disc = next(polls)

    m.drive.on_command = change
    m.call("switch")
    assert bytes(m.uc.mem_read(0x2C00, 1024)) == directory(music)


if __name__ == "__main__":
    check(Path(sys.argv[1]).read_bytes())
    print("ok")
