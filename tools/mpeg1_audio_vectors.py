#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Writes the tables and the test streams of crates/top-mpeg1-audio.

Usage: tools/mpeg1_audio_vectors.py [--check] [--dump DIRECTORY]

The streams are made here from a random sequence: every allocation table,
joint stereo, check codes and layer I. A decoder that shares no code with the
crate computes their output with the exact formulas of the crate header, quirk
5, in whole numbers. It works on bit strings and does the sums as they are
written. A third computation of the same frames in floating point checks that
the formulas stay within the claimed distance of exact arithmetic.

--dump writes the streams and samples as files, to compare with other
decoders.
"""

import math
import pathlib
import random
import sys

SOURCE = pathlib.Path(__file__).parent.parent / "crates/top-mpeg1-audio/src"

# ETSI EN 300 401 V1.4.1, table C.1, entries 0 to 256, times 2^21.
WINDOW = [
    0, -1, -1, -1, -1, -1, -1, -2, -2, -2, -2, -3,
    -3, -4, -4, -5, -5, -6, -7, -7, -8, -9, -10, -11,
    -13, -14, -16, -17, -19, -21, -24, -26, -29, -31, -35, -38,
    -41, -45, -49, -53, -58, -63, -68, -73, -79, -85, -91, -97,
    -104, -111, -117, -125, -132, -139, -147, -154, -161, -169, -176, -183,
    -190, -196, -202, -208, 213, 218, 222, 225, 227, 228, 228, 227,
    224, 221, 215, 208, 200, 189, 177, 163, 146, 127, 106, 83,
    57, 29, -2, -36, -72, -111, -153, -197, -244, -294, -347, -401,
    -459, -519, -581, -645, -711, -779, -848, -919, -991, -1064, -1137, -1210,
    -1283, -1356, -1428, -1498, -1567, -1634, -1698, -1759, -1817, -1870, -1919, -1962,
    -2001, -2032, -2057, -2075, -2085, -2087, -2080, -2063, 2037, 2000, 1952, 1893,
    1822, 1739, 1644, 1535, 1414, 1280, 1131, 970, 794, 605, 402, 185,
    -45, -288, -545, -814, -1095, -1388, -1692, -2006, -2330, -2663, -3004, -3351,
    -3705, -4063, -4425, -4788, -5153, -5517, -5879, -6237, -6589, -6935, -7271, -7597,
    -7910, -8209, -8491, -8755, -8998, -9219, -9416, -9585, -9727, -9838, -9916, -9959,
    -9966, -9935, -9863, -9750, -9592, -9389, -9139, -8840, -8492, -8092, -7640, -7134,
    6574, 5959, 5288, 4561, 3776, 2935, 2037, 1082, 70, -998, -2122, -3300,
    -4533, -5818, -7154, -8540, -9975, -11455, -12980, -14548, -16155, -17799, -19478, -21189,
    -22929, -24694, -26482, -28289, -30112, -31947, -33791, -35640, -37489, -39336, -41176, -43006,
    -44821, -46617, -48390, -50137, -51853, -53534, -55178, -56778, -58333, -59838, -61289, -62684,
    -64019, -65290, -66494, -67629, -68692, -69679, -70590, -71420, -72169, -72835, -73415, -73908,
    -74313, -74630, -74856, -74992, 75038,
]
SUFFIX = [2**n - 1 for n in range(5, 14)]
TOP = [3, 5, 7, 9, 15, 31]
WIDE = [3, 7, 15] + SUFFIX + [2**14 - 1, 2**15 - 1, 2**16 - 1]
MIDDLE = [3, 5, 7, 9, 15] + SUFFIX + [2**16 - 1]
LOW = [3, 5, 9, 15] + SUFFIX + [2**14 - 1, 2**15 - 1]
HIGH = [WIDE] * 3 + [MIDDLE] * 8 + [TOP + [65535]] * 12
ROWS = {
    27: HIGH + [[3, 5, 65535]] * 4,
    30: HIGH + [[3, 5, 65535]] * 7,
    8: [LOW] * 2 + [LOW[:7]] * 6,
    12: [LOW] * 2 + [LOW[:7]] * 10,
}
GROUPED = {3: 5, 5: 7, 9: 10}
RATES = {
    1: [32 * n for n in range(1, 15)],
    2: [32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384],
}
HERTZ = [44100, 48000, 32000]


def check_code(bits):
    code = 0xFFFF
    for bit in bits:
        code = code << 1 ^ (0x18005 if code >> 15 ^ int(bit) else 0)
        code &= 0xFFFF
    return f"{code:016b}"


class Case:
    """One stream. `sblimit` names the layer II table that it must use."""

    def __init__(self, name, layer, hertz, kbit, mode, frames=2, bound=3, protect=False, sblimit=32):
        self.name, self.layer, self.hertz, self.kbit, self.mode = name, layer, hertz, kbit, mode
        self.frames, self.extension, self.protect = frames, bound, protect
        self.sblimit = sblimit
        self.channels = 1 if mode == 3 else 2
        self.bound = min(sblimit, 4 * (bound + 1)) if mode == 1 else sblimit
        self.random = random.Random(name)

    def length(self, padding):
        rate = self.kbit * 1000
        if self.layer == 1:
            return (12 * rate // self.hertz + padding) * 4
        return 144 * rate // self.hertz + padding

    def frame(self, padding):
        """Returns the bytes and the parsed fields."""
        r = self.random
        head = "1" * 13 + {1: "11", 2: "10"}[self.layer] + ("0" if self.protect else "1")
        side = f"{RATES[self.layer].index(self.kbit) + 1:04b}{HERTZ.index(self.hertz):02b}{padding}0"
        side += f"{self.mode:02b}{self.extension if self.mode == 1 else 0:02b}0000"
        size = self.length(padding) * 8 - 32 - 16 * self.protect
        streams = [(c, b) for b in range(self.sblimit) for c in range(self.channels if b < self.bound else 1)]
        levels = self.allocate(streams, size)
        allocation = "".join(self.allocation_bits(b, levels[c, b]) for c, b in streams)
        used = [(c, b) for b in range(self.sblimit) for c in range(self.channels) if levels[self.owner(c, b)]]
        selection, factors = {}, {}
        for key in used:
            selection[key] = r.randrange(4) if self.layer == 2 else 2
            count = {0: 3, 1: 2, 2: 1, 3: 2}[selection[key]]
            factors[key] = [r.choice([r.randrange(5, 24), r.randrange(0, 63)]) for _ in range(count)]
        body = "".join(f"{factor:06b}" for key in used for factor in factors[key])
        granules, size_of = (12, 3) if self.layer == 2 else (12, 1)
        codes = {}
        for granule in range(granules):
            for key in streams:
                count = levels[key]
                if not count:
                    continue
                values = [r.randrange(count) for _ in range(size_of)]
                for i, value in enumerate(values):
                    codes[key + (size_of * granule + i,)] = value
                if self.layer == 2 and count in GROUPED:
                    joined = values[0] + count * values[1] + count**2 * values[2]
                    body += f"{joined:0{GROUPED[count]}b}"
                else:
                    body += "".join(f"{value:0{count.bit_length()}b}" for value in values)
        chosen = "".join(f"{selection[key]:02b}" for key in used) if self.layer == 2 else ""
        guarded = side + allocation + chosen
        check = check_code(guarded) if self.protect else ""
        bits = head + side + check + allocation + chosen + body
        assert len(bits) <= self.length(padding) * 8, self.name
        bits = bits.ljust(self.length(padding) * 8, "0")
        data = bytes(int(bits[i : i + 8], 2) for i in range(0, len(bits), 8))
        return data, self.rebuild(levels, selection, factors, codes)

    def owner(self, channel, band):
        return (channel if band < self.bound else 0, band)

    def allocation_bits(self, band, count):
        if self.layer == 1:
            return f"{count.bit_length() - 1 if count else 0:04b}"
        row = ROWS[self.sblimit][band]
        width = len(row).bit_length()
        return f"{row.index(count) + 1 if count else 0:0{width}b}"

    def allocate(self, streams, size):
        """Random levels that fit, with the largest possible cost of the rest."""
        r, levels = self.random, dict.fromkeys(streams, 0)
        room = size - sum(len(self.allocation_bits(b, 0)) for _, b in streams)
        for key in r.sample(streams, len(streams)):
            row = ROWS[self.sblimit][key[1]] if self.layer == 2 else [2**n - 1 for n in range(2, 16)]
            shared = 2 if key[1] >= self.bound else 1
            for _ in range(4):
                count = r.choice(row)
                if self.layer == 1:
                    cost = 6 * shared + 12 * count.bit_length()
                else:
                    cost = 20 * shared + 12 * GROUPED.get(count, 3 * count.bit_length())
                if cost <= room:
                    levels[key], room = count, room - cost
                    break
        return levels

    def rebuild(self, levels, selection, factors, codes):
        """Per channel and time: 32 of (code, levels, scale factor index)."""
        slots = 36 if self.layer == 2 else 12
        order = {0: (0, 1, 2), 1: (0, 0, 1), 2: (0, 0, 0), 3: (0, 1, 1)}
        out = []
        for channel in range(self.channels):
            rows = []
            for slot in range(slots):
                row = [None] * 32
                for band in range(self.sblimit):
                    key = self.owner(channel, band)
                    if levels[key]:
                        which = order[selection[channel, band]][3 * slot // slots]
                        row[band] = (codes[key + (slot,)], levels[key], factors[channel, band][which])
                rows.append(row)
            out.append(rows)
        return out


def window(i):
    if i > 256:
        return WINDOW[512 - i] * (1 if i % 64 == 0 else -1)
    return WINDOW[i]


def rounded(a, b):
    return (2 * a + b) // (2 * b)


COS = [round(2**30 * math.cos(m * math.pi / 64)) for m in range(128)]
CUBE = [round(2**26 * 2 ** (1 - n / 3)) for n in range(3)]


def synthesize(rows, exact):
    """One channel, from the standard's flow with shifting registers."""
    line, out = [0] * 1024, []
    for row in rows:
        values = []
        for entry in row:
            if entry is None:
                values.append(0)
                continue
            code, levels, factor = entry
            if exact:
                values.append((2 * code - levels + 1) / levels * 2 ** (1 - factor / 3))
            else:
                above = (2 * code - levels + 1) * CUBE[factor % 3]
                values.append(rounded(above, levels * 2 ** (factor // 3)))
        fresh = []
        for i in range(64):
            if exact:
                angles = (math.cos((16 + i) * (2 * k + 1) * math.pi / 64) for k in range(32))
                fresh.append(sum(a * s for a, s in zip(angles, values)))
            else:
                total = sum(COS[(16 + i) * (2 * k + 1) % 128] * s for k, s in enumerate(values))
                fresh.append(rounded(total, 2**32))
        line = fresh + line[:960]
        folded = []
        for i in range(8):
            folded += line[128 * i : 128 * i + 32] + line[128 * i + 96 : 128 * i + 128]
        for j in range(32):
            total = sum(folded[j + 32 * i] * window(j + 32 * i) for i in range(16))
            out.append(total / 2 if exact else rounded(total, 2**25))
    return out


def cases():
    yield Case("two_table_27", 2, 48000, 64, 3, sblimit=27)
    yield Case("two_table_27_at_44100", 2, 44100, 160, 0, sblimit=27, frames=3)
    yield Case("two_table_30_joint", 2, 44100, 224, 1, bound=1, protect=True, sblimit=30, frames=3)
    yield Case("two_table_30_at_32000", 2, 32000, 96, 3, sblimit=30)
    yield Case("two_table_8_joint", 2, 48000, 96, 1, bound=0, protect=True, sblimit=8)
    yield Case("two_table_12_dual", 2, 32000, 96, 2, protect=True, sblimit=12)
    yield Case("one_stereo", 1, 44100, 256, 0, protect=True, frames=4)
    yield Case("one_joint", 1, 48000, 192, 1, bound=2, protect=True, frames=3)
    yield Case("one_single", 1, 32000, 96, 3, frames=3)


def array(declaration, element, values, per_line, form):
    lines = [
        "    " + " ".join(form(value) + "," for value in values[i : i + per_line])
        for i in range(0, len(values), per_line)
    ]
    body = "\n".join(lines)
    return f"#[rustfmt::skip]\n{declaration}: [{element}; {len(values)}] = [\n{body}\n];\n"


HEAD = (
    "// SPDX-License-Identifier: MPL-2.0\n"
    "//! Written by `tools/mpeg1_audio_vectors.py`; do not edit.\n\n"
)


def number(value):
    sign, text = "-" if value < 0 else "", str(abs(value))
    groups = []
    while text:
        groups.insert(0, text[-3:])
        text = text[:-3]
    return sign + "_".join(groups)


def tables():
    text = HEAD
    text += "/// `round(2^30 * cos(m * pi / 64))`.\n"
    text += array("pub(crate) const COS", "i32", COS, 8, number)
    text += "\n/// `round(2^26 * 2^(1 - n / 3))`.\n"
    text += array("pub(crate) const CUBE", "i64", CUBE, 3, number)
    text += "\n/// First half of the synthesis window in Q16.\n"
    text += array("pub(crate) const WINDOW", "i32", WINDOW, 12, number)
    return text


def fnv(samples):
    value = 0xCBF29CE484222325
    for pair in samples:
        for sample in pair:
            for byte in (sample & 0xFFFF).to_bytes(2, "big"):
                value = (value ^ byte) * 0x100000001B3 & 0xFFFFFFFFFFFFFFFF
    return value


def vectors(dump):
    text = HEAD
    text += "pub struct Vector {\n    pub name: &'static str,\n    pub stream: &'static [u8],\n"
    text += "    pub samples: usize,\n    /// FNV-1a over left and right, high byte first.\n"
    text += "    pub hash: u64,\n}\n\n#[rustfmt::skip]\npub const VECTORS: &[Vector] = &[\n"
    worst = 0
    for case in cases():
        stream, rows = b"", [[] for _ in range(case.channels)]
        for index in range(case.frames):
            data, parsed = case.frame(index % 2)
            stream += data
            for channel, part in zip(rows, parsed):
                channel += part
        whole = [synthesize(channel, False) for channel in rows]
        for channel, samples in zip(rows, whole):
            real = synthesize(channel, True)
            worst = max(worst, max(abs(a - b) for a, b in zip(samples, real)))
        clipped = [[min(32767, max(-32768, s)) for s in channel] for channel in whole]
        pairs = list(zip(clipped[0], clipped[-1]))
        if dump:
            dump.joinpath(case.name + f".mp{case.layer}").write_bytes(stream)
            raw = b"".join(s.to_bytes(2, "little", signed=True) for pair in pairs for s in pair)
            dump.joinpath(case.name + ".raw").write_bytes(raw)
        digits = f"{fnv(pairs):016x}"
        text += f'    Vector {{\n        name: "{case.name}",\n        stream: &[\n'
        for i in range(0, len(stream), 16):
            text += "            " + " ".join(f"0x{b:02x}," for b in stream[i : i + 16]) + "\n"
        text += f"        ],\n        samples: {len(pairs)},\n"
        text += f"        hash: 0x{'_'.join(digits[i : i + 4] for i in range(0, 16, 4))},\n    }},\n"
    assert worst < 0.51, worst
    print(f"largest distance from exact arithmetic: {worst:.4f} steps")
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
