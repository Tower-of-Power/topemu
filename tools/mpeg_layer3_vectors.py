#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Writes the tables and the test streams of layer III in crates/top-mpeg1-audio.

Usage: tools/mpeg_layer3_vectors.py [--check] [--dump DIRECTORY]

The streams are made here from random sequences. Together they use every code
table, block shape, sampling rate and kind of joint stereo; coverage() checks
that. A decoder that shares no code with the crate computes their output with
the formulas of quirk 7 of `layer3.rs`, in whole numbers. The same decoder in
floating point checks the claimed accuracy.

The code words and band widths are read from `layer3/codes.rs`, which is
written by hand.

--dump writes the streams and samples as files, to compare with other
decoders.
"""

import math
import pathlib
import random
import re
import sys

from mpeg1_audio_vectors import array, check_code, fnv, number, rounded, window

SOURCE = pathlib.Path(__file__).parent.parent / "crates/top-mpeg1-audio/src/layer3"
HEAD = (
    "// SPDX-License-Identifier: MPL-2.0\n"
    "//! Written by `tools/mpeg_layer3_vectors.py`; do not edit.\n\n"
)
HERTZ = [44100, 48000, 32000, 22050, 24000, 16000]
KBIT = [
    [32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320],
    [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
]
NORMAL, START, SHORT_BLOCK, STOP = range(4)


def constant(name):
    """The numbers of a table in codes.rs, as nested lists."""
    text = (SOURCE / "codes.rs").read_text()
    body = re.search(rf"\b{name}: [^=]*= (\[.*?\]);", text, re.S).group(1)
    return eval(body.replace("(", "[").replace(")", "]"), {"__builtins__": {}})


def words(name):
    """{(length, word): symbol} of a code table."""
    entries = [(e >> 8 & 31, e >> 13, e & 255) for e in constant(name)]
    return {(length, word >> (19 - length)): symbol for length, word, symbol in entries}


LONG, SHORT, BOOST = constant("LONG"), constant("SHORT"), constant("BOOST")
FACTOR_BITS, LOW_COUNTS = constant("FACTOR_BITS"), constant("LOW_COUNTS")
PAIR_TABLES = constant("PAIR_TABLES")
PAIRS = [words(f"PAIRS_{n}") for n in (1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 12, 13, 15, 16, 24)]
QUADS = [words("QUADS_0"), words("QUADS_1")]


def low_widths(code, intensity):
    """The row of LOW_COUNTS and the four widths, from a field of MPEG-2."""
    if intensity:
        code >>= 1
        if code < 180:
            return 3, [code // 36, code // 6 % 6, code % 6, 0]
        if code < 244:
            return 4, [(code - 180) // 16, (code - 180) // 4 % 4, code % 4, 0]
        return 5, [(code - 244) // 3, (code - 244) % 3, 0, 0]
    if code < 400:
        return 0, [code // 80, code // 16 % 5, code // 4 % 4, code % 4]
    if code < 500:
        return 1, [(code - 400) // 20, (code - 400) // 4 % 5, code % 4, 0]
    return 2, [(code - 500) // 3, (code - 500) % 3, 0, 0]


# The two kinds of arithmetic.


class Whole:
    LIMIT = 2**28
    LEAST = 1

    @staticmethod
    def factor(x):
        return math.floor(x * 2**30 + 0.5)

    @classmethod
    def limited(cls, x):
        return max(-cls.LIMIT, min(cls.LIMIT, x))

    @classmethod
    def scaled(cls, x):
        return cls.limited(rounded(x, 2**30))

    @classmethod
    def line(cls, count, gain):
        cube = count**4 * 2**72
        low, high = 0, 2**48
        while high - low > 1:
            middle = (low + high) // 2
            low, high = (middle, high) if middle**3 <= cube else (low, middle)
        power = low + (8 * cube > (2 * low + 1) ** 3)
        value = rounded(power * cls.factor(2 ** (gain % 4 / 4)), 2 ** (28 - gain // 4))
        return max(1, min(value, cls.LIMIT))

    @classmethod
    def down(cls, quarters):
        return rounded(cls.factor(2 ** (-(quarters % 4) / 4)), 2 ** (quarters // 4))

    matrix = staticmethod(lambda total: rounded(total, 2**32))
    sample = staticmethod(lambda total: rounded(total, 2**25))


class Real:
    factor = staticmethod(lambda x: x)
    limited = staticmethod(lambda x: x)
    scaled = staticmethod(lambda x: x)
    line = staticmethod(lambda count, gain: count ** (4 / 3) * 2 ** (gain / 4))
    down = staticmethod(lambda quarters: 2 ** (-quarters / 4))
    matrix = staticmethod(lambda total: total)
    # The window is in units of 2^-16, a sample in units of 2^-15.
    sample = staticmethod(lambda total: total / 2)


COS = [math.cos(m * math.pi / 72) for m in range(144)]
ALIAS = [-0.6, -0.535, -0.33, -0.185, -0.095, -0.041, -0.0142, -0.0037]
ALIAS = [(1 / math.sqrt(1 + c * c), c / math.sqrt(1 + c * c)) for c in ALIAS]
TANGENT = [math.tan(p * math.pi / 12) for p in range(6)]
PAN = [t / (1 + t) for t in TANGENT] + [1.0]


def tables():
    whole = Whole.factor
    text = HEAD
    text += "/// `round(2^30 * 2^(i / 4))`.\n"
    text += array("pub(super) const QUARTERS", "u32", [whole(2 ** (i / 4)) for i in range(4)], 4, number)
    text += "\n/// `round(2^30 * cos(m * pi / 72))`.\n"
    text += array("pub(super) static COS", "i32", [whole(c) for c in COS], 6, number)
    pairs = [[whole(own), whole(other)] for own, other in ALIAS]
    form = lambda pair: f"[{number(pair[0])}, {number(pair[1])}]"
    text += "\n/// `1 / sqrt(1 + c^2)` and `c / sqrt(1 + c^2)` for the eight coefficients `c`.\n"
    text += array("pub(super) const ALIAS", "[i64; 2]", pairs, 2, form)
    text += "\n/// Share of the left channel, `t / (1 + t)` with `t = tan(p * pi / 12)`.\n"
    text += array("pub(super) const PAN", "i64", [whole(p) for p in PAN], 4, number)
    text += "\n/// `round(2^30 * 2^(-i / 4))`.\n"
    text += array("pub(super) const DOWN", "i64", [whole(2 ** (-i / 4)) for i in range(4)], 4, number)
    text += "\n/// `round(2^30 / sqrt(2))`.\n"
    text += f"pub(super) const HALF_ROOT: i64 = {number(whole(math.sqrt(0.5)))};\n"
    return text


# The decoder. Fields of a granule and channel are in a dictionary.


class Reader:
    def __init__(self, data):
        self.bits = "".join(f"{byte:08b}" for byte in data)
        self.at = 0

    def take(self, count):
        self.at += count
        assert self.at <= len(self.bits)
        return int(self.bits[self.at - count : self.at] or "0", 2)

    def symbol(self, table):
        word = 0
        for length in range(1, 20):
            word = 2 * word + self.take(1)
            if (length, word) in table:
                return table[length, word]
        raise AssertionError("no such code word")


def split(rate, shape, mixed):
    """How many long bands, and the first short one."""
    if shape != SHORT_BLOCK:
        return 22, 13
    return ((8 if rate < 3 else 6), 3) if mixed else (0, 0)


def bands(rate, part):
    """(width, window) of each band."""
    long, short = split(rate, part["shape"], part["mixed"])
    found = [(width, None) for width in LONG[rate][:long]]
    return found + [(width, w) for width in SHORT[rate][short:] for w in range(3)]


class Decoder:
    def __init__(self, kind):
        self.kind = kind
        self.stored = b""
        self.overlap = [[[0] * 18 for _ in range(32)] for _ in range(2)]
        self.line = [[0] * 1024 for _ in range(2)]
        self.cos = [kind.factor(c) for c in COS]
        self.matrix = [kind.factor(math.cos(m * math.pi / 64)) for m in range(128)]
        self.out = []
        self.used = set()

    def frame(self, data):
        head = Reader(data[:4])
        assert head.take(12) == 0xFFF
        low = head.take(1) == 0
        assert head.take(2) == 1
        protected = head.take(1) == 0
        head.take(4)
        rate = head.take(2) + 3 * low
        head.take(2)
        mode, middle, intensity = head.take(2), head.take(1), head.take(1)
        joint = mode == 1
        channels, granules = 1 if mode == 3 else 2, 1 if low else 2
        start = 6 if protected else 4
        main = start + side_bytes(low, channels)
        begin, shared, parts = self.side(Reader(data[start:main]), low, rate, channels, granules)
        assert begin <= len(self.stored)
        reader = Reader(self.stored[len(self.stored) - begin :] + data[main:])
        self.stored = (self.stored + data[main:])[-511:]
        factors = [None, None]
        for g in range(granules):
            lines = [[0] * 576, [0] * 576]
            for c in range(channels):
                part = parts[g][c]
                end = reader.at + part["length"]
                keep = shared[c] if g else 0
                self.factors(reader, part, factors[c], keep, low, bool(joint and intensity and c))
                factors[c] = part["factors"]
                lines[c] = self.lines(reader, part, rate, end)
                assert reader.at <= end
                reader.at = end
            if joint:
                self.stereo(lines, parts[g][1], rate, middle, intensity)
            rows = [self.hybrid(lines[c], parts[g][c], rate, c) for c in range(channels)]
            sides = [self.synthesis(rows[c], c) for c in range(channels)]
            self.out += zip(sides[0], sides[-1])
        self.used |= {("rate", rate), ("mode", mode, joint and middle, joint and intensity)}
        self.used.add(("reservoir", begin > 0))

    def side(self, bits, low, rate, channels, granules):
        begin = bits.take(8 if low else 9)
        bits.take({(True, 1): 1, (True, 2): 2, (False, 1): 5, (False, 2): 3}[low, channels])
        shared = [0 if low else bits.take(4) for _ in range(channels)]
        parts = [[self.part(bits, low, rate) for _ in range(channels)] for _ in range(granules)]
        assert bits.at == len(bits.bits)
        return begin, shared, parts

    def part(self, bits, low, rate):
        part = {"length": bits.take(12), "pairs": bits.take(9), "gain": bits.take(8)}
        part |= {"compress": bits.take(9 if low else 4), "shape": NORMAL, "mixed": 0}
        part["window_gain"] = [0] * 3
        if bits.take(1):
            part |= {"shape": bits.take(2), "mixed": bits.take(1)}
            assert part["shape"] != NORMAL
            part["tables"] = [bits.take(5), bits.take(5), 0]
            part["window_gain"] = [bits.take(3) for _ in range(3)]
            part["regions"] = [54 if low and part["shape"] != SHORT_BLOCK else 36, 576]
        else:
            part["tables"] = [bits.take(5) for _ in range(3)]
            first = bits.take(4) + 1
            second = first + bits.take(3) + 1
            part["regions"] = [sum(LONG[rate][:first]), sum(LONG[rate][:second])]
        part["boost"] = 0 if low else bits.take(1)
        part |= {"step": 4 if bits.take(1) else 2, "quad": bits.take(1)}
        self.used.add(("shape", low, part["shape"], part["mixed"]))
        return part

    def factors(self, bits, part, before, keep, low, intensity):
        short = part["shape"] == SHORT_BLOCK
        found = part["factors"] = []
        illegal = part["illegal"] = []
        if low:
            row, widths = low_widths(part["compress"], intensity)
            part["boost"] = int(row == 2)
            counts = LOW_COUNTS[row][1 + part["mixed"] if short else 0]
            for count, width in zip(counts, widths):
                for _ in range(count):
                    found.append(bits.take(width))
                    illegal.append(width > 0 and found[-1] == 2**width - 1)
            self.used.add(("row", row, short, part["mixed"]))
        else:
            first, second = FACTOR_BITS[part["compress"]]
            if short:
                groups = [(17 if part["mixed"] else 18, first, 0), (18, second, 0)]
            else:
                groups = [(6, first, 8), (5, first, 4), (5, second, 2), (5, second, 1)]
            for count, width, bit in groups:
                for _ in range(count):
                    found.append(before[len(found)] if keep & bit else bits.take(width))
            illegal += [factor >= 7 for factor in found]
            self.used.add(("shared", keep > 0))
        # The highest bands have none.
        missing = 3 if short else 1
        found += [0] * missing
        illegal += [False] * missing

    def lines(self, bits, part, rate, end):
        gains = []
        for index, (width, w) in enumerate(bands(rate, part)):
            gain = part["gain"] - 210 - part["step"] * part["factors"][index]
            if w is not None:
                gain -= 8 * part["window_gain"][w]
            elif part["boost"]:
                gain -= part["step"] * BOOST[index]
            gains += [gain] * width
        assert len(gains) == 576
        values = []
        for pair in range(part["pairs"]):
            region = sum(2 * pair >= line for line in part["regions"])
            number_of = part["tables"][region]
            table, more = PAIR_TABLES[number_of]
            self.used.add(("table", number_of))
            if not table:
                values += [0, 0]
                continue
            both = bits.symbol(PAIRS[table - 1])
            for value in (both >> 4, both & 15):
                if value == 15:
                    value += bits.take(more)
                values.append(-value if value and bits.take(1) else value)
        while len(values) < 576 and bits.at < end:
            which = bits.symbol(QUADS[part["quad"]])
            self.used.add(("quad", part["quad"]))
            for i in (8, 4, 2, 1):
                values.append((-1 if bits.take(1) else 1) if which & i else 0)
        out = [0] * 576
        for i, value in enumerate(values[:576]):
            if value:
                size = self.kind.line(abs(value), gains[i])
                out[i] = size if value > 0 else -size
        return out

    def stereo(self, lines, part, rate, middle, intensity):
        kind = self.kind
        left, right = lines
        places, start = [], 0
        for width, w in bands(rate, part):
            places.append((range(start, start + width), w))
            start += width
        filled = [any(right[i] for i in place) for place, _ in places]
        any_short = any(f and w is not None for f, (_, w) in zip(filled, places))
        for index, (place, w) in enumerate(places):
            above = [f for f, (_, other) in list(zip(filled, places))[index:] if other == w]
            covered = intensity and not any(above) and not (w is None and any_short)
            source = index
            if w is None:
                source = min(index, 20)
            elif index >= len(places) - 3:
                source = index - 3
            if covered:
                self.used.add(("illegal", rate > 2, part["illegal"][source]))
            if covered and not part["illegal"][source]:
                position = part["factors"][source]
                if rate < 3:
                    share = kind.factor(PAN[position])
                    pan = share, kind.factor(1) - share
                else:
                    quarters = (position + 1) // 2 * (1 + part["compress"] % 2)
                    pan = kind.factor(1), kind.down(quarters)
                    pan = pan[::-1] if position % 2 else pan
                for i in place:
                    left[i], right[i] = (kind.scaled(left[i] * p) for p in pan)
            elif middle:
                half = kind.factor(math.sqrt(0.5))
                for i in place:
                    both = left[i] + right[i], left[i] - right[i]
                    left[i], right[i] = (kind.scaled(x * half) for x in both)

    def transform(self, lines, angle):
        """`angle` is 1 for 18 lines and 3 for 6."""
        size = len(lines)
        out = []
        for i in range(2 * size):
            phase = 2 * i + 1 + size
            total = sum(x * self.cos[angle * phase * (2 * k + 1) % 144] for k, x in enumerate(lines))
            out.append(self.kind.scaled(total))
        return out

    def windowed(self, lines, shape):
        kind, one = self.kind, self.kind.factor(1)
        sine = [self.cos[(2 * i + 1 - 36) % 144] for i in range(36)]
        steep = [self.cos[(3 * (2 * i + 1) - 36) % 144] for i in range(12)]
        if shape == SHORT_BLOCK:
            out = [0] * 36
            for w in range(3):
                for i, x in enumerate(self.transform(lines[w::3], 3)):
                    out[6 + 6 * w + i] += kind.scaled(x * steep[i])
            return [kind.limited(x) for x in out]
        if shape == START:
            sine[18:] = [one] * 6 + steep[6:] + [0] * 6
        elif shape == STOP:
            sine[:18] = [0] * 6 + steep[:6] + [one] * 6
        return [kind.scaled(x * w) for x, w in zip(self.transform(lines, 1), sine)]

    def hybrid(self, lines, part, rate, channel):
        kind, shape, mixed = self.kind, part["shape"], part["mixed"]
        smooth = 32
        if shape == SHORT_BLOCK:
            smooth = 2 if mixed else 0
            ordered, start = [], 0
            for width, w in bands(rate, part):
                if w is None:
                    ordered += lines[start : start + width]
                elif w == 0:
                    three = [lines[start + i * width : start + (i + 1) * width] for i in range(3)]
                    ordered += [x for group in zip(*three) for x in group]
                start += width
            lines = ordered
        for band in range(1, smooth):
            for i, pair in enumerate(ALIAS):
                own, other = map(kind.factor, pair)
                below, above = 18 * band - 1 - i, 18 * band + i
                x, y = lines[below], lines[above]
                lines[below] = kind.scaled(x * own - y * other)
                lines[above] = kind.scaled(y * own + x * other)
        rows = [[0] * 32 for _ in range(18)]
        for band in range(32):
            own = NORMAL if mixed and band < 2 else shape
            fresh = self.windowed(lines[18 * band : 18 * band + 18], own)
            for i in range(18):
                value = kind.limited(fresh[i] + self.overlap[channel][band][i])
                rows[i][band] = -value if band % 2 and i % 2 else value
            self.overlap[channel][band] = fresh[18:]
        return rows

    def synthesis(self, rows, channel):
        out = []
        for row in rows:
            fresh = []
            for i in range(64):
                total = sum(x * self.matrix[(16 + i) * (2 * k + 1) % 128] for k, x in enumerate(row))
                fresh.append(self.kind.matrix(total))
            line = self.line[channel] = fresh + self.line[channel][:960]
            folded = []
            for i in range(8):
                folded += line[128 * i : 128 * i + 32] + line[128 * i + 96 : 128 * i + 128]
            for j in range(32):
                total = sum(folded[j + 32 * i] * window(j + 32 * i) for i in range(16))
                out.append(self.kind.sample(total))
        return out


# The streams.


def side_bytes(low, channels):
    if low:
        return 17 if channels == 2 else 9
    return 32 if channels == 2 else 17


def field(value, width):
    return f"{value:0{width}b}" if width else ""


class Case:
    """`joint` has the bits of the header: 2 for sum and difference, 1 for intensity. `mixed` is
    the share of short blocks that are mixed. `tables` are the code tables to choose from."""

    def __init__(self, name, rate, kbit, mode, joint=0, frames=3, shapes=None, mixed=0, **rest):
        self.name, self.rate, self.kbit, self.mode, self.joint = name, rate, kbit, mode, joint
        self.frames, self.shapes, self.mixed = frames, shapes, mixed
        self.protect, self.padding = rest.get("protect", False), rest.get("padding", False)
        self.tables = rest.get("tables", [t for t in range(32) if t not in (4, 14)])
        self.low, self.channels = rate > 2, 1 if mode == 3 else 2
        self.granules = 1 if self.low else 2
        self.side = side_bytes(self.low, self.channels)

    def build(self):
        """The frames. A choice that does not fit is made again from another seed."""
        for attempt in range(1000):
            self.random = random.Random(f"{self.name} {attempt}")
            found = self.attempt()
            if found:
                return found
        raise AssertionError(self.name)

    def length(self, padding):
        return 72000 * self.granules * self.kbit // HERTZ[self.rate] + padding

    def attempt(self):
        r = self.random
        self.before = [NORMAL] * 2
        heads, rooms, main, spare = [], [], b"", 0
        for index in range(self.frames):
            padding = int(self.padding and index % 2 == 0)
            room = self.length(padding) - 4 - 2 * self.protect - self.side
            made = self.main_data(8 * (spare + room))
            if made is None:
                return None
            shared, parts = made
            bits = "".join(part["bits"] for part in parts)
            size = (len(bits) + 7) // 8
            left = spare + room - size
            after = min(left, 255 if self.low else 511)
            main += int(bits.ljust(8 * size, "0") or "0", 2).to_bytes(size, "big")
            # What no later frame can reach.
            main += bytes(r.randrange(256) for _ in range(left - after))
            heads.append(self.head(padding, spare, shared, parts))
            rooms.append(room)
            spare = after
        main += bytes(spare)
        out = []
        for head, room in zip(heads, rooms):
            out.append(head + main[:room])
            main = main[room:]
        return out

    def head(self, padding, begin, shared, parts):
        index = KBIT[self.low].index(self.kbit) + 1
        first = "1" * 12 + field(not self.low, 1) + "01" + field(not self.protect, 1)
        second = field(index, 4) + field(self.rate % 3, 2) + f"{padding}0"
        second += field(self.mode, 2) + field(self.joint, 2) + "0000"
        side = field(begin, 8 if self.low else 9)
        side += "0" * {(True, 1): 1, (True, 2): 2, (False, 1): 5, (False, 2): 3}[self.low, self.channels]
        side += "" if self.low else "".join(field(s, 4) for s in shared[: self.channels])
        side += "".join(self.side_bits(part) for part in parts)
        assert len(side) == 8 * self.side
        check = check_code(second + side) if self.protect else ""
        bits = first + second + check + side
        return int(bits, 2).to_bytes(len(bits) // 8, "big")

    def side_bits(self, part):
        bits = field(len(part["bits"]), 12) + field(part["pairs"], 9) + field(part["gain"], 8)
        bits += field(part["compress"], 9 if self.low else 4)
        if part["shape"]:
            bits += "1" + field(part["shape"], 2) + field(part["mixed"], 1)
            bits += "".join(field(t, 5) for t in part["tables"][:2])
            bits += "".join(field(g, 3) for g in part["window_gain"])
        else:
            bits += "0" + "".join(field(t, 5) for t in part["tables"])
            bits += field(part["counts"][0], 4) + field(part["counts"][1], 3)
        bits += "" if self.low else field(part["boost"], 1)
        return bits + field(part["coarse"], 1) + field(part["quad"], 1)

    def main_data(self, available):
        """The parts of one frame, or None if they do not fit."""
        r, parts, shared = self.random, [], [0, 0]
        for g in range(self.granules):
            for c in range(self.channels):
                used = sum(len(part["bits"]) for part in parts)
                rest = self.granules * self.channels - len(parts)
                budget = min(int((available - used) / rest * r.choice([1, 1, 1, 0.5])), 4095)
                if c == 0 or not self.joint:
                    # Only the orders that the standard allows.
                    after = {NORMAL: (0, 1), START: (2,), SHORT_BLOCK: (2, 3), STOP: (0, 1)}
                    allowed = after[self.before[c]] if self.shapes is None else self.shapes
                    shape = r.choice(allowed)
                    mixed = int(shape == SHORT_BLOCK and r.random() < self.mixed)
                part = self.part(shape, mixed, c, g, shared)
                self.before[c] = shape
                self.fill(part, budget, bool(self.joint & 1 and c))
                if len(part["bits"]) > budget:
                    return None
                parts.append(part)
        return shared, parts

    def part(self, shape, mixed, c, g, shared):
        r, bits = self.random, ""
        intensity = bool(self.joint & 1 and c)
        part = {"shape": shape, "mixed": mixed, "gain": r.randrange(145, 170)}
        part |= {"coarse": r.randrange(2), "quad": r.randrange(2), "boost": 0}
        part["window_gain"] = [r.randrange(4) for _ in range(3)]
        if self.low:
            starts = [0, 360, 488, 512] if intensity else [0, 400, 500, 512]
            kind = r.randrange(3)
            part["compress"] = r.randrange(starts[kind], starts[kind + 1])
            row, widths = low_widths(part["compress"], intensity)
            counts = LOW_COUNTS[row][1 + mixed if shape == SHORT_BLOCK else 0]
            groups = list(zip(counts, widths))
        else:
            part["compress"] = r.randrange(14 if intensity else 16)
            first, second = FACTOR_BITS[part["compress"]]
            if shape == SHORT_BLOCK:
                groups = [(17 if mixed else 18, first), (18, second)]
            else:
                part["boost"] = r.randrange(2)
                groups = [(6, first), (5, first), (5, second), (5, second)]
                if g == 1 and self.before[c] != SHORT_BLOCK and r.random() < 0.5:
                    shared[c] = r.randrange(16)
                    groups = [x for i, x in enumerate(groups) if not shared[c] >> (3 - i) & 1]
        for count, width in groups:
            bits += "".join(field(r.randrange(2**width), width) for _ in range(count))
        part["bits"] = bits
        if shape:
            part["regions"] = [54 if self.low and shape != SHORT_BLOCK else 36, 576]
        else:
            first, second = part["counts"] = r.randrange(16), r.randrange(8)
            widths = LONG[self.rate]
            part["regions"] = [sum(widths[: first + 1]), sum(widths[: first + second + 2])]
        part["tables"] = [r.choice(self.tables) for _ in range(2 if shape else 3)]
        return part

    def fill(self, part, budget, intensity):
        """Code words up to the budget. The right channel of intensity stereo gets few."""
        r, bits = self.random, part["bits"]
        part["pairs"] = 0
        for pair in range(r.randrange(60 if intensity else 289)):
            table, more = PAIR_TABLES[part["tables"][sum(2 * pair >= x for x in part["regions"])]]
            word = ""
            if table:
                choices = [r.choice(list(PAIRS[table - 1].items())) for _ in range(2)]
                if r.random() < 0.7:
                    choices.sort(key=lambda item: (item[1] >> 4) + (item[1] & 15))
                (length, code), both = choices[0]
                word = field(code, length)
                for value in (both >> 4, both & 15):
                    if value == 15:
                        word += field(r.randrange(2 ** min(more, 3)), more)
                    word += r.choice("01") if value else ""
            if len(bits) + len(word) > budget:
                break
            bits += word
            part["pairs"] += 1
        room = (576 - 2 * part["pairs"]) // 4
        for _ in range(r.randrange(4 if intensity else room + 1)):
            (length, code), which = r.choice(list(QUADS[part["quad"]].items()))
            word = field(code, length) + "".join(r.choice("01") for _ in range(which.bit_count()))
            if len(bits) + len(word) > budget:
                break
            bits += word
        part["bits"] = bits


def cases():
    plain = [0, 1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 12, 13, 15]
    yield Case("long", 0, 128, 0, shapes=[NORMAL], padding=True)
    yield Case("short", 1, 80, 3, shapes=[SHORT_BLOCK])
    yield Case("mixed", 2, 64, 3, mixed=0.7, frames=4, tables=plain)
    yield Case("switched", 0, 128, 2, tables=plain)
    yield Case("sum_and_difference", 1, 112, 1, joint=2, protect=True)
    yield Case("intensity", 0, 96, 1, joint=1)
    yield Case("both_joint", 2, 80, 1, joint=3, mixed=0.5, frames=4, protect=True)
    yield Case("low_single", 3, 56, 3, frames=5, protect=True, padding=True)
    yield Case("low_stereo", 4, 80, 0, mixed=0.5, frames=6)
    yield Case("low_intensity", 5, 48, 1, joint=1, mixed=0.5, frames=8)
    yield Case("low_both_joint", 3, 64, 1, joint=3, mixed=0.5, frames=6)


def coverage(used):
    wanted = {("table", t) for t in range(32) if t not in (4, 14)}
    wanted |= {("quad", q) for q in range(2)} | {("rate", rate) for rate in range(6)}
    wanted |= {("shape", low, shape, 0) for low in (False, True) for shape in range(4)}
    wanted |= {("shape", low, SHORT_BLOCK, 1) for low in (False, True)}
    wanted |= {("illegal", low, illegal) for low in (False, True) for illegal in (False, True)}
    wanted |= {("reservoir", True), ("shared", True)}
    wanted |= {("row", row, False, 0) for row in range(6)}
    assert not wanted - used, sorted(map(str, wanted - used))


def vectors(dump):
    text = HEAD + "use crate::vectors::Vector;\n\n"
    text += "#[rustfmt::skip]\npub const VECTORS: &[Vector] = &[\n"
    worst, used = 0, set()
    for case in cases():
        whole, real = Decoder(Whole), Decoder(Real)
        frames = case.build()
        for data in frames:
            whole.frame(data)
            real.frame(data)
        used |= whole.used
        stream = b"".join(frames)
        both = [(a, b) for pair in zip(whole.out, real.out) for a, b in zip(*pair)]
        error = max(abs(a - b) for a, b in both)
        square = math.sqrt(sum((a - b) ** 2 for a, b in both) / len(both))
        peak = max(abs(a) for a, _ in both)
        print(f"{case.name}: {len(stream)} bytes, peak {peak}, error {error:.4f}, rms {square:.4f}")
        assert square < 0.3, case.name
        worst = max(worst, error)
        pairs = [tuple(min(32767, max(-32768, s)) for s in pair) for pair in whole.out]
        if dump:
            dump.joinpath(case.name + ".mp3").write_bytes(stream)
            raw = b"".join(s.to_bytes(2, "little", signed=True) for pair in pairs for s in pair)
            dump.joinpath(case.name + ".raw").write_bytes(raw)
        digits = f"{fnv(pairs):016x}"
        text += f'    Vector {{\n        name: "{case.name}",\n        stream: &[\n'
        for i in range(0, len(stream), 16):
            text += "            " + " ".join(f"0x{b:02x}," for b in stream[i : i + 16]) + "\n"
        text += f"        ],\n        samples: {len(pairs)},\n"
        text += f"        hash: 0x{'_'.join(digits[i : i + 4] for i in range(0, 16, 4))},\n    }},\n"
    coverage(used)
    assert worst < 0.51, worst
    return text + "];\n"


def main():
    arguments = sys.argv[1:]
    dump = pathlib.Path(arguments[arguments.index("--dump") + 1]) if "--dump" in arguments else None
    for name, text in (("tables.rs", tables()), ("vectors.rs", vectors(dump))):
        path = SOURCE / name
        if "--check" in arguments:
            if path.read_text() != text:
                sys.exit(f"{path} is out of date")
        else:
            path.write_text(text)


if __name__ == "__main__":
    main()
