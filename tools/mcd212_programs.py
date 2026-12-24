#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Writes the test programs of crates/top-mcd212 and the hashes of their pictures.

Usage: tools/mcd212_programs.py [--check]

A program is what a title leaves in memory: a field control list and line
control lists for both channels, coded pictures, and the registers the
processor writes. This file holds the programs and a second model of the chip
that draws them. The model follows the datasheet (MCD212/D rev 0) and the
Green Book, chapter V, position by position. It shares no code or structure
with the Rust renderer, which is line based. Where the documents are silent it
makes the choices that the crate records in U-4622 and U-4624.

The hash is 64-bit FNV-1a over every position of the active lines of the last
two fields, in order, as four bytes: 0x80 for external video or 0, red, green,
blue.
"""

import multiprocessing
import pathlib
import sys

OUT = pathlib.Path(__file__).parent.parent / "crates/top-mcd212/src/programs.rs"
BANK = 0x200000
ICA, DCA, PICTURE = 0x400, 0x8000, 0x20000
CF, FD, SM = 0x4000, 0x2000, 0x1000
ENABLE = 0x8300
DELTA = [0, 1, 4, 9, 16, 27, 44, 79, 128, 177, 212, 229, 240, 247, 252, 255]


# --- Programs -------------------------------------------------------------


def table(banks, seed):
    """Instructions that load whole banks with colours made from a sequence."""
    out, x = [], seed
    for bank in banks:
        out.append(0xC3000000 | bank)
        for entry in range(64):
            x = (x * 0x41C64E6D + 0x3039) & 0xFFFFFFFF
            out.append((0x80 | entry) << 24 | (x >> 8 & 0xFCFCFC))
    return out


def reload_video(address):
    return 0x40000000 | address


class Program:
    """`lists` and `noise` are what the Rust test puts in memory."""

    def __init__(self, name, dcr=CF, csr=0, ddr=(0, 0), fields=1):
        self.name, self.dcr, self.csr, self.ddr = name, dcr, csr, ddr
        self.fields = fields
        self.lists, self.noise = [], []

    def words(self, address, words, stride=0, times=1):
        self.lists.append((address, stride, times, words))
        return self

    def field_lists(self, one, two=()):
        """Both field lists; each also loads the line list pointer and stops."""
        for channel, words in enumerate((one, two)):
            base = channel * BANK
            end = [0x50000000 | base | PICTURE]
            pointer = [0x20000000 | base | DCA]
            self.words(base + ICA, [0x10000000] + pointer + list(words) + end)
        return self

    def line_lists(self, channel, rows):
        """Line lists that repeat every len(rows) lines."""
        words = []
        for row in rows:
            words += row + [0] * (16 - len(row))
        times = 320 // len(rows)
        return self.words(channel * BANK + DCA, words, 64 * len(rows), times)

    def picture(self, address, count, seed, keep=0xFF, add=0):
        self.noise.append((address, count, seed, keep, add))
        return self

    def memory(self):
        memory = {}
        for address, stride, times, words in self.lists:
            for time in range(times):
                for i, word in enumerate(words):
                    for j, byte in enumerate(word.to_bytes(4, "big")):
                        memory[address + time * stride + 4 * i + j] = byte
        for address, count, x, keep, add in self.noise:
            for i in range(count):
                x = (x * 25173 + 13849) % 65536
                memory[address + i] = x >> 8 & keep | add
        return memory


def programs():
    a, b = PICTURE, BANK + PICTURE
    noise = 110_000

    yield (
        Program("clut8")
        .field_lists(table(range(4), 1) + [0xC0000001, 0xC1000008, 0xDB00003F])
        .picture(a, noise, 1)
    )
    keyed = [
        [0xC4000000 | 0x40C080, 0xC7FCFC3C, 0xC1000901],
        [0xC4808080, 0xC77C7C7C, 0xC1000108],
        [0xC2000001, 0xC1000109],
        [0xC2000000, 0xC1000901],
    ]
    yield (
        Program("clut7_with_colour_keys_and_order")
        .field_lists(
            table(range(4), 2) + [0xC0000303, 0xDB00003F, 0xD8000005],
            [0xC6404040, 0xC97C7C7C, 0xDC000030],
        )
        .line_lists(0, keyed)
        .picture(a, noise, 2)
        .picture(b, noise, 3)
    )
    halves = [[0xC0000504], [0xC0400504, 0xDB000010], [0xDB000028], [0xC0000504, 0xDB000000]]
    starts = [[0xCB108080], [0xCB80A040, 0xDC00003F], [0xDC000015], [0xCB4060C0]]
    yield (
        Program("clut77_over_dyuv_with_weights")
        .field_lists(table(range(4), 4) + [0xC1000808, 0xDB000020], [0xDC00001F])
        .line_lists(0, halves)
        .line_lists(1, starts)
        .picture(a, noise, 4)
        .picture(b, 220_000, 5, 0x77)
    )
    yield (
        Program("clut4_double_with_hold")
        .field_lists(
            table(range(4), 6) + [0xC0000B0B, 0xC1800801, 0xC4000000, 0xC7FCFCFC ^ 0x808080, 0xDB00003F],
            [0xDC00003F],
        )
        .line_lists(0, [[0xD9000000], [0xD9800003], [0xD9800010], [0xD9800001]])
        .line_lists(1, [[0xDA800005], [0xDA000005], [0xDA800000]])
        .picture(a, noise, 6)
        .picture(b, noise, 7)
    )
    # One run-length line each, started again by every line list.
    seven = [0x05860307, 0x88400910, 0xFF021112, 0x93641400]
    three = [0x2BC50291, 0x20352ADD, 0x40F70000]
    yield (
        Program("run_lengths", ddr=(0x200, 0x200))
        .field_lists(
            table(range(4), 8) + [0xC0000B03, 0xC1800808, 0xDB00003F], [0xDC00003F]
        )
        .line_lists(0, [[reload_video(a), 0xC2000000], [reload_video(a + 4), 0xC2000001]])
        .line_lists(1, [[reload_video(b)], [reload_video(b)], [reload_video(b + 4)]])
        .words(a, seven)
        .words(b, three)
    )
    arrow = [0xCF000000 | row << 16 | (0xFFFF << row & 0xFFFF) for row in range(16)]
    yield (
        Program("dyuv_and_cursor", dcr=CF | FD, fields=14)
        .field_lists(
            table(range(2), 9) + arrow + [0xC0000005, 0xC1000008, 0xDB00003F]
            + [0xCD014064, 0xCEC9000D, 0xCA7F8080]
        )
        .line_lists(0, [[0xCA408080], [0xCA7010F0, 0xCD0202FA], [0xCAF0F010]])
        .picture(a, 220_000, 9)
    )
    yield (
        Program("rgb555_over_backdrop", csr=0x2)
        .field_lists([0xC0040100, 0xC1000208, 0xD8000006], [0xDC00003F])
        .line_lists(0, [[0xD8000000 | color] for color in range(16)] + [[0xC1000A08]])
        .picture(a, noise, 10)
        .picture(b, noise, 11)
    )
    windows = [
        [0xD0900032, 0xD1C04100, 0xD2612110, 0xD3900200, 0xD4000000],
        [0xD0F07C10, 0xD1000000],
        [0xC0080301, 0xD0900040, 0xD1800240, 0xD4900100, 0xD5E00180, 0xD6000000, 0xD2000000],
        [0xC0000301, 0xD0900100, 0xD1900080, 0xD2800200],
        [0xC1000B03, 0xD0911140, 0xD18002A0, 0xD2000000],
    ]
    yield (
        Program("mosaic_files_and_mattes", dcr=0, ddr=(0x300, 0x700))
        .field_lists(
            table(range(4), 12) + [0xC0000301, 0xC1000C05, 0xDB00003F, 0xC4000000, 0xC77C7C7C],
            [0xDC000020],
        )
        .line_lists(0, [row + [0x10000000] * (8 - len(row)) for row in windows])
        .picture(a, noise, 12)
        .picture(b, noise, 13)
    )
    yield (
        Program("interlaced_60_hz_with_parameters", dcr=FD | SM, csr=0x2, fields=2)
        .words(ICA, [0x20000000 | DCA, 0x20000000 | DCA])
        .words(ICA + 8, table(range(4), 14) + [0xC0000003, 0xC1000008, 0xDB00003F, 0x50000000 | a])
        .line_lists(0, [[0x78000000], [0x78000003], [0x7800000B], [0x60000000, 0x30000000 | DCA]])
        .picture(a, noise, 15)
    )
    # Lines with blank edges: the cursor counts from the first shown position.
    tests = [(0, 3), (2, 4), (4, 5), (6, 6), (12, 13), (14, 14), (5, 0), (1, 11)]
    mattes = [0x900020, 0x910040, 0x800060, 0x810080, 0x9000A0, 0x9100C0, 0x8000E0, 0x810100]
    rows = [[reload_video(a), 0xC1000000 | two << 8 | one] for one, two in tests]
    rows[1].append(0xCD0142C8)
    rows[5].append(0xCD014064)
    yield (
        Program("blank_edges_and_every_test", csr=0x2, ddr=(0x200, 0))
        .field_lists(
            table(range(4), 16)
            + [0xCF000000 | row << 16 | 0xA5C3 >> row % 3 for row in range(16)]
            + [(0xD0 + i) << 24 | value for i, value in enumerate(mattes)]
            + [0xC0000303, 0xC4808080, 0xC77C7C7C, 0xDB00003F, 0xCD014064, 0xCE80800D],
            [0xC6404040, 0xC97C7C7C, 0xDC000028],
        )
        .line_lists(0, rows)
        .words(a, [0x05860107, 0x88400922, 0x95107790, 0x00000000])
        .picture(b, noise, 17)
    )


# --- Second model ---------------------------------------------------------


def component(value):
    return min(255, max(0, value))


class Chip:
    def __init__(self, program):
        self.program, self.memory = program, program.memory()
        self.table = [0] * 256
        self.reg = [{}, {}]
        self.bank = [0, 2]
        self.mosaic = [program.ddr[c] >> 10 & 3 for c in (0, 1)]
        self.kind = [program.ddr[c] >> 8 & 3 for c in (0, 1)]
        self.video, self.lines = [0, 0], [0, 0]
        self.blink, self.dark = 0, False

    def get(self, code):
        """A register from the only channel that may load it."""
        owner = 1 if code in (0xC6, 0xC9, 0xCB, 0xDA, 0xDC) else 0
        return self.reg[owner].get(code, 0)

    def word(self, address):
        return int.from_bytes(bytes(self.memory.get(address + i, 0) for i in range(4)), "big")

    def load(self, channel, word):
        code, value = word >> 24, word & 0xFFFFFF
        if code < 0xC0:
            self.table[self.bank[channel] * 64 + code - 0x80] = value & 0xFCFCFC
        elif code == 0xC3:
            self.bank[channel] = value & 3 | 2 * channel
        elif code == 0xCF:
            self.reg[channel][code, value >> 16 & 15] = value & 0xFFFF
        elif 0xD0 <= code < 0xD8:
            self.reg[0][code] = value
        else:
            self.reg[channel][code] = value

    def run(self, channel, address, count, by_line):
        """Returns True when the line list pointer was loaded."""
        moved = False
        for i in range(count):
            word = self.word(address + 4 * i)
            top = word >> 28
            if top >= 8:
                self.load(channel, word)
            elif top == 7:
                self.mosaic[channel] = word >> 2 & 3
                self.kind[channel] = word & 3
            elif top in (4, 5):
                assert top == 5 or by_line, "no program jumps in a field list"
                self.video[channel] = word & 0x3FFFFF
            elif top == 3 or top == 2 and not by_line:
                self.lines[channel] = word & 0x3FFFFF
                moved = True
            if top in (0, 3, 5):
                break
        return moved

    def field(self, odd, drawn):
        """One field; returns its lines as lists of (external, r, g, b).

        A field that is not drawn only runs its lists: the addresses of the
        pictures start again with each field."""
        p = self.program
        control = self.get(0xCE)
        off, on = control >> 16 & 7, control >> 19 & 7
        if off:
            self.blink += 1
            if self.blink >= 12 * (off if self.dark else on):
                self.blink, self.dark = 0, not self.dark
        else:
            self.blink, self.dark = 0, False
        start = ICA + (4 if p.dcr & SM and not odd else 0)
        for channel in (1, 0):
            self.run(channel, start + channel * BANK, 2000, False)
        narrow, sixty, st = not p.dcr & CF, p.dcr & FD, p.csr & 2
        rows = 240 if sixty else 240 if st else 280
        out = []
        for row in range(rows):
            for channel in (1, 0):
                if not self.run(channel, self.lines[channel], 8 if narrow else 16, True):
                    self.lines[channel] += 64
            if not drawn:
                continue
            coded = 720 if bool(narrow) != bool(st) else 768
            line = self.line(row, coded)
            if narrow:
                line = line[:720]
            elif st:
                edge = [(0,) + (0 if sixty else 16,) * 3] * 24
                line = edge + line + edge
            out.append(line)
        return out

    def next(self, channel):
        byte = self.memory.get(self.video[channel], 0)
        self.video[channel] += 1
        return byte

    def plane(self, plane, code, width):
        """Colour, colour key and transparency bit of each position."""
        out = []
        if plane == 0 and self.get(0xC0) >> 8 & 15 == 1:
            code = 0
        if code == 0:
            return [((16,) * 3, None, None)] * width
        repeat = 2 << self.mosaic[plane] if self.kind[plane] == 3 else 1
        if code == 1 and plane == 1:
            while len(out) < width:
                pixel = self.next(0) << 8 | self.next(1)
                color = tuple((pixel >> shift & 31) << 3 for shift in (10, 5, 0))
                out += [(color, None, pixel >> 15)] * 2 * repeat
            return out[:width]
        if code == 5:
            return self.dyuv(plane, width)
        base = 128 if plane or code == 4 and self.get(0xC0) >> 22 & 1 else 0
        key, mask = self.get((0xC4, 0xC6)[plane]), self.get((0xC7, 0xC9)[plane])
        while len(out) < width:
            byte, count = self.next(plane), repeat
            runs = self.kind[plane] == 2
            if runs and byte > 127:
                count = self.next(plane) or width
            if code == 11:
                pair = [byte >> 4, byte & 15]
                if runs:
                    pair = [entry & 7 for entry in pair]
            else:
                pair = [byte if code == 1 and not runs else byte & 127] * 2
            pixels = []
            for entry in pair:
                stored = self.table[base + entry]
                match = (stored ^ key) & ~mask & 0xFCFCFC == 0
                pixels.append((tuple(stored.to_bytes(3, "big")), int(match), None))
            out += pixels * count
        return out[:width]

    def dyuv(self, plane, width):
        y, u, v = self.get(0xCA + plane).to_bytes(3, "big")
        ys, us, vs = [], [], []
        for _ in range(width // 4):
            high, low = self.next(plane), self.next(plane)
            u, v = (u + DELTA[high >> 4]) % 256, (v + DELTA[low >> 4]) % 256
            for code in (high & 15, low & 15):
                y = (y + DELTA[code]) % 256
                ys.append(y)
            us.append(u)
            vs.append(v)
        out = []
        for i, y in enumerate(ys):
            u, v = us[i // 2], vs[i // 2]
            if i % 2 and i // 2 + 1 < len(us):
                u, v = (u + us[i // 2 + 1]) // 2, (v + vs[i // 2 + 1]) // 2
            u, v = u - 128, v - 128
            rgb = 351 * v >> 8, -86 * u - 179 * v >> 8, 444 * u >> 8
            color = tuple(component(y + part) // 2 * 2 for part in rgb)
            out += [(color, None, None)] * 2
        return out

    def held(self, plane, code, pixels):
        value = self.get(0xD9 + plane)
        size = (value & 255) * (1 if code == 11 else 2)
        if not value >> 23 or size == 0:
            return pixels
        return [(pixels[x // size * size][0],) + pixel[1:] for x, pixel in enumerate(pixels)]

    def mattes(self, width):
        """Flags and weights at each position."""
        split = self.get(0xC0) >> 19 & 1
        groups = [range(4), range(4, 8)] if split else [range(8)]
        queues = [[self.reg[0].get(0xD0 + i, 0) for i in group] for group in groups]
        flags, weights = [0, 0], [self.get(0xDB) & 63, self.get(0xDC) & 63]
        for x in range(width):
            for index, queue in enumerate(queues):
                if queue and queue[0] >> 20 and queue[0] & 1023 == x:
                    value = queue.pop(0)
                    op = value >> 20
                    if op & 8:
                        flags[index if split else value >> 16 & 1] = op & 1
                    if op & 4:
                        weights[op >> 1 & 1] = value >> 10 & 63
            yield list(flags), list(weights)

    @staticmethod
    def clear(code, key, bit, flags):
        want = 0 if code & 8 else 1
        test = code & 7
        if test == 0:
            return want == 1
        if test == 1:
            return key == want
        if test == 2:
            return bit == want
        flag = flags[1 - test % 2] == want
        return flag or test > 4 and key == want

    def line(self, row, width):
        coding, clear = self.get(0xC0), self.get(0xC1)
        if coding >> 8 & 15 == 1:
            planes = [self.plane(0, 0, width), self.plane(1, 1, width)]
        else:
            planes = [self.plane(0, coding & 15, width), self.plane(1, coding >> 8 & 15, width)]
        planes = [self.held(i, coding >> 8 * i & 15, plane) for i, plane in enumerate(planes)]
        out = []
        for x, (flags, weights) in enumerate(self.mattes(width)):
            shown, colors = [], []
            for i in (0, 1):
                color, key, bit = planes[i][x]
                shown.append(not self.clear(clear >> 8 * i & 15, key, bit, flags))
                colors.append([((c - 16) * weights[i] >> 6) + 16 for c in color])
            front = 1 if self.get(0xC2) & 7 == 1 else 0
            if not any(shown):
                out.append((0x80 if coding >> 18 & 1 else 0,) + self.four_bit(self.get(0xD8)))
                continue
            if clear >> 23:
                parts = [front if shown[front] else 1 - front]
            else:
                parts = [i for i in (0, 1) if shown[i]]
            mixed = [16 + sum(colors[i][c] - 16 for i in parts) for c in range(3)]
            out.append((0,) + tuple(component(c) for c in mixed))
        self.cursor(row, out)
        return out

    @staticmethod
    def four_bit(color):
        level = 230 if color & 8 else 122
        return tuple(level if color & bit else 16 for bit in (4, 2, 1))

    def cursor(self, row, out):
        control, position = self.get(0xCE), self.get(0xCD)
        color = control & 15
        if not control >> 23 or self.dark and not control >> 22 & 1:
            return
        if self.dark:
            color ^= 7
        y = row - (position >> 12 & 1023)
        if not 0 <= y < 16:
            return
        pattern = self.reg[0].get((0xCF, y), 0)
        size = 1 if control >> 15 & 1 else 2
        for x in range(16 * size):
            at = (position & 1023) + x
            if pattern >> 15 - x // size & 1 and at < len(out):
                out[at] = (0,) + self.four_bit(color)


def picture_hash(program):
    chip, value = Chip(program), 0xCBF29CE484222325
    for field in range(program.fields):
        for line in chip.field(field % 2 == 0, field + 2 >= program.fields):
            for pixel in line:
                for byte in pixel:
                    value = (value ^ byte) * 0x100000001B3 & 0xFFFFFFFFFFFFFFFF
    return value


# --- Output ---------------------------------------------------------------


def grouped(value, digits):
    text = f"{value:0{digits}x}"
    return "0x" + "_".join(text[i : i + 4] for i in range(0, digits, 4))


def text_of(program):
    out = "    Program {\n"
    out += f'        name: "{program.name}",\n'
    out += f"        dcr: 0x{program.dcr | ENABLE:04x},\n        csr: 0x{program.csr:04x},\n"
    out += f"        ddr: [0x{program.ddr[0]:04x}, 0x{program.ddr[1]:04x}],\n"
    out += f"        fields: {program.fields},\n        lists: &[\n"
    for address, stride, times, words in program.lists:
        out += "            List {\n"
        out += f"                address: {grouped(address, 8)},\n"
        out += f"                stride: {stride},\n                times: {times},\n"
        out += "                words: &[\n"
        for i in range(0, len(words), 6):
            row = " ".join(grouped(word, 8) + "," for word in words[i : i + 6])
            out += f"                    {row}\n"
        out += "                ],\n            },\n"
    out += "        ],\n        noise: &[\n"
    for address, count, seed, keep, add in program.noise:
        out += "            Noise {\n"
        out += f"                address: {grouped(address, 8)},\n"
        out += f"                count: {count:_},\n                seed: {seed},\n"
        out += f"                keep: 0x{keep:02x},\n                add: 0x{add:02x},\n"
        out += "            },\n"
    out += "        ],\n"
    out += f"        hash: {grouped(picture_hash(program), 16)},\n    }},\n"
    return out


def main():
    text = "// SPDX-License-Identifier: MPL-2.0\n"
    text += "//! Written by `tools/mcd212_programs.py`; do not edit.\n\n"
    text += "use crate::program_tests::{List, Noise, Program};\n\n"
    text += "#[rustfmt::skip]\npub const PROGRAMS: &[Program] = &[\n"
    with multiprocessing.Pool(4) as pool:
        text += "".join(pool.map(text_of, programs())) + "];\n"
    if "--check" in sys.argv[1:]:
        if OUT.read_text() != text:
            sys.exit(f"{OUT} is out of date")
    else:
        OUT.write_text(text)


if __name__ == "__main__":
    main()
