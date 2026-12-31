# SPDX-License-Identifier: MPL-2.0
"""Count NES-family media from local container headers and file sizes."""

from __future__ import annotations

import argparse
import codecs
import json
import os
import stat
from collections import Counter
from dataclasses import dataclass
from pathlib import Path


EXTENSIONS = {".nes", ".unf", ".unif", ".fds", ".qd", ".nsf", ".nsfe"}
TIMINGS = ("NTSC", "PAL", "Multi-region", "Dendy")
CORE = {0, 1, 2, 3, 4, 7, 9, 10, 11, 21, 22, 23, 25, 34, 66, 69, 71, 155, 206}
EXPANSION_AUDIO = {5, 19, 24, 26, 85}
IMPLEMENTED_TIER_2 = {
    13,
    14,
    16,
    18,
    27,
    28,
    32,
    33,
    36,
    37,
    38,
    41,
    45,
    47,
    48,
    64,
    65,
    68,
    67,
    70,
    72,
    75,
    73,
    74,
    76,
    77,
    78,
    79,
    80,
    81,
    83,
    86,
    87,
    88,
    89,
    90,
    92,
    93,
    94,
    97,
    95,
    96,
    104,
    105,
    107,
    112,
    113,
    114,
    115,
    116,
    117,
    118,
    119,
    132,
    133,
    136,
    143,
    144,
    145,
    147,
    137,
    138,
    139,
    140,
    141,
    148,
    149,
    150,
    152,
    153,
    154,
    157,
    158,
    159,
    162,
    163,
    164,
    165,
    167,
    168,
    178,
    177,
    180,
    172,
    173,
    184,
    185,
    188,
    189,
    190,
    192,
    121,
    123,
    126,
    176,
    12,
    187,
    191,
    194,
    245,
    249,
    193,
    195,
    198,
    199,
    207,
    208,
    209,
    210,
    211,
    215,
    216,
    219,
    224,
    227,
    228,
    232,
    234,
    240,
    241,
    242,
    243,
    244,
    246,
    250,
    252,
    253,
    257,
    262,
    263,
    264,
    91,
    156,
    518,
    519,
    521,
    523,
    268,
    285,
    292,
    298,
    328,
    355,
    422,
    481,
    497,
    512,
    513,
    514,
    515,
    516,
    533,
    534,
    542,
    544,
    547,
    551,
    552,
    553,
    555,
    558,
    560,
}
TIERS = (
    "Tier 1 Core",
    "Tier 1 Expansion Audio",
    "FDS",
    "NSF / Music",
    "Deferred Arcade",
    "Tier 2",
    "Unknown / Malformed",
)
NES_DEVICES = {0x02, 0x0B, 0x0C, 0x0F}
FAMICOM_DEVICES = {0x03, 0x0D, 0x0E, 0x10, *range(0x12, 0x18), 0x20, 0x21, 0x23}
DISK_ID = b"\x01*NINTENDO-HVC*"
UNSPECIFIED = "Unspecified"

# Board aliases recognized by top-cart's loader, grouped by mapper/submapper.
UNIF_BOARDS = {
    name: board
    for board, names in {
        (0, 0): "NROM NROM-128 NROM-256 RROM",
        (1, 0): (
            "SAROM SBROM SCROM SC1ROM SFROM SF1ROM SFEXPROM SGROM SIROM SJROM "
            "SKROM SLROM SL1ROM SL2ROM SL3ROM SLRROM SMROM SNROM SOROM SUROM SXROM"
        ),
        (1, 5): "SEROM SHROM SH1ROM",
        (2, 0): "UNROM UOROM",
        (3, 0): "CNROM",
        (13, 0): "CPROM",
        (4, 0): "TBROM TCROM TEROM TFROM TGROM TKROM TLROM TL1ROM TL2ROM TNROM TR1ROM TSROM TVROM",
        (7, 0): "ANROM AMROM AOROM",
        (9, 0): "PNROM PEEOROM",
        (10, 0): "FJROM FKROM",
        (66, 0): "MHROM GNROM",
        (118, 0): "TKSROM TLSROM",
        (119, 0): "TQROM",
        (206, 0): "DRROM DE1ROM",
    }.items()
    for name in names.split()
}
UNIF_EXACT_BOARDS = {
    "BANDAI-FCG-1": (16, 4),
    "BANDAI-FCG-2": (16, 4),
    "BANDAI-LZ93D50": (16, 5),
    "BANDAI-FCG-3": (153, 0),
    "BANDAI-74*161/161/32": (70, 0),
    "BANDAI-74*161/161/32A": (152, 0),
    "IREM-G101": (32, 0),
    "IREM-G101A": (32, 1),
    "IREM-H3001": (65, 0),
    "IREM-IF-12": (78, 3),
    "JALECO-JF-05": (87, 0),
    "JALECO-JF-06": (87, 0),
    "JALECO-JF-07": (87, 0),
    "JALECO-JF-08": (87, 0),
    "JALECO-JF-09": (87, 0),
    "JALECO-JF-10": (87, 0),
    "JALECO-JF-11": (140, 0),
    "JALECO-JF-14": (140, 0),
    "JALECO-JF-13": (86, 0),
    "JALECO-JF-17": (72, 0),
    "UNL-H2288": (123, 0),
    "UNL-SHERO": (262, 0),
    "UNL-KOF97": (263, 0),
    "UNL-SL1632": (14, 0),
    "UNL-DRAGONFIGHTER": (292, 0),
    "UNL-TF1201": (298, 0),
    "UNL-8237": (215, 0),
    "UNL-8237A": (215, 1),
    "UNL-SA-9602B": (513, 0),
    "UNL-Sachen-8259A": (141, 0),
    "UNL-Sachen-8259B": (138, 0),
    "UNL-Sachen-8259C": (139, 0),
    "UNL-Sachen-8259D": (137, 0),
    "UNL-Sachen-74LS374N": (150, 0),
    "JALECO-JF-16": (78, 1),
    "JALECO-JF-23": (18, 0),
    "JALECO-JF-24": (18, 0),
    "JALECO-JF-25": (18, 0),
    "JALECO-JF-26": (18, 0),
    "JALECO-JF-27": (18, 0),
    "JALECO-JF-28": (18, 0),
    "JALECO-JF-29": (18, 0),
    "JALECO-JF-30": (18, 0),
    "JALECO-JF-31": (18, 0),
    "JALECO-JF-32": (18, 0),
    "JALECO-JF-33": (18, 0),
    "JALECO-JF-34": (18, 0),
    "JALECO-JF-35": (18, 0),
    "JALECO-JF-36": (18, 0),
    "JALECO-JF-37": (18, 0),
    "JALECO-JF-38": (18, 0),
    "JALECO-JF-39": (18, 0),
    "JALECO-JF-40": (18, 0),
    "TAITO-TC0190": (33, 0),
    "TAITO-TC0690": (48, 0),
    "TAITO-X1-005": (80, 0),
    "TAITO-X1-005A": (207, 0),
    "TENGEN-800032": (64, 0),
    "SUNSOFT-1": (184, 0),
    "SUNSOFT-2": (93, 0),
    "SUNSOFT-4": (68, 0),
    "KONAMI-VRC-1": (75, 0),
    "AVE-NINA-03": (79, 0),
    "AVE-NINA-06": (79, 0),
    "NAMCO-3433": (88, 0),
    "NAMCO-3443": (88, 0),
    "NAMCO-3453": (154, 0),
    "NAMCO-175": (210, 1),
    "NAMCO-340": (210, 2),
    "HVC-UN1ROM": (94, 0),
    "HVC-UNROMA": (180, 0),
    "CAMERICA-BF9096": (232, 0),
    "CAMERICA-BF9096A": (232, 1),
    "ACTION53": (28, 0),
    "UNL-22211": (132, 0),
    "UNL-YOKO": (264, 0),
    "UNL-DANCE2000": (518, 0),
    "UNL-RT-01": (328, 0),
    "3D-BLOCK": (355, 0),
    "UNL-EH8813A": (519, 0),
    "BMC-GF-401CD": (285, 1),
    "DREAMTECH01": (521, 0),
    "UNL-PCI556": (38, 0),
    "UNL-SA-72008": (133, 0),
    "COOLBOY": (268, 0),
    "MINDKIDS": (268, 1),
    "NES-HKROM": (4, 1),
    "CAMERICA-BF9097": (71, 1),
    "AVE-NINA-001": (34, 1),
    "NES-BNROM": (34, 2),
    "SUNSOFT-FME-7": (69, 0),
    "SUNSOFT-5B": (69, 0),
}
UNIF_PREFIXES = ("NES-", "HVC-", "UNL-", "BTL-", "BMC-")
MAX_BOARD_NAME = max(
    max(map(len, UNIF_EXACT_BOARDS)),
    max(map(len, UNIF_BOARDS)) + max(map(len, UNIF_PREFIXES)),
)


class Malformed(ValueError):
    """Recognized media with invalid framing or header fields."""


@dataclass(frozen=True)
class Media:
    container: str
    tier: str
    mapper: int | None = None
    submapper: int | None = None
    timing: str = UNSPECIFIED
    console: str = UNSPECIFIED
    dirty: bool = False
    mapper_69_audio: str | None = None


def read_exact(stream, length):
    data = stream.read(length)
    if len(data) != length:
        raise Malformed
    return data


def nes2_rom_size(low, high, unit):
    if high != 15:
        return (low | (high << 8)) * unit
    exponent = low >> 2
    if exponent >= 60:
        raise Malformed
    return (1 << exponent) * (2 * (low & 3) + 1)


def cartridge(container, mapper, submapper, timing, console, dirty=False, audio=None):
    if console not in {"NES", "Famicom"}:
        tier = "Deferred Arcade"
    elif mapper in CORE:
        tier = "Tier 1 Core"
    elif mapper in EXPANSION_AUDIO:
        tier = "Tier 1 Expansion Audio"
    else:
        tier = "Tier 2"
    audio_label = None
    if mapper == 69:
        audio_label = {True: "Sunsoft 5B", False: "Sunsoft FME-7", None: UNSPECIFIED}[audio]
    return Media(container, tier, mapper, submapper, timing, console, dirty, audio_label)


def parse_ines(raw, size):
    if len(raw) != 16:
        raise Malformed
    version = raw[7] & 0x0C
    nes2 = version == 8
    dirty = not nes2 and (version != 0 or any(raw[12:16]))
    mapper = (raw[6] >> 4) | (0 if dirty else raw[7] & 0xF0)
    console_code = 0 if dirty else raw[7] & 3
    trainer = 512 if raw[6] & 4 else 0
    device = misc = 0
    submapper = None
    if nes2:
        container = "NES 2.0"
        mapper |= (raw[8] & 15) << 8
        submapper = raw[8] >> 4
        timing = TIMINGS[raw[12] & 3]
        prg = nes2_rom_size(raw[4], raw[9] & 15, 16_384)
        chr_size = nes2_rom_size(raw[5], raw[9] >> 4, 8_192)
        if any(15 in (value & 15, value >> 4) for value in raw[10:12]):
            raise Malformed
        device = raw[15] & 0x7F
        misc = raw[14] & 3
    else:
        container = "iNES 1.0"
        timing = UNSPECIFIED if dirty else TIMINGS[raw[9] & 1]
        prg = (raw[4] or 256) * 16_384
        chr_size = raw[5] * 8_192
        if console_code == 3:
            raise Malformed
    if prg == 0 or size < 16 + trainer + prg + chr_size + misc:
        raise Malformed

    if console_code == 1:
        console = "Vs. System"
    elif console_code == 2:
        console = "PlayChoice-10"
    elif console_code == 3 and raw[13] & 15:
        console = f"Extended ({raw[13] & 15})"
    elif device in FAMICOM_DEVICES or (device not in NES_DEVICES and timing == "Dendy"):
        console = "Famicom"
    else:
        console = "NES"
    return cartridge(container, mapper, submapper, timing, console, dirty)


def read_unif_string(stream, length, board=False):
    """Validate a NUL-terminated UTF-8 field with bounded reads and storage."""
    decoder = codecs.getincrementaldecoder("utf-8")()
    terminated = False
    nonempty = False
    name = "" if board else None
    trailing_space = False
    while length:
        block = read_exact(stream, min(length, 4096))
        length -= len(block)
        if terminated:
            if any(block):
                raise Malformed
            continue
        value, nul, padding = block.partition(b"\0")
        terminated = bool(nul)
        if any(padding):
            raise Malformed
        decoded = decoder.decode(value, final=terminated)
        if not board:
            continue
        trimmed = decoded.strip()
        nonempty |= bool(trimmed)
        if name is not None and trimmed:
            if (
                len(name) + len(trimmed) > MAX_BOARD_NAME
                or (name and (trailing_space or decoded[0].isspace()))
            ):
                name = None
            else:
                name += trimmed
        if decoded:
            trailing_space = decoded[-1].isspace()
    if not terminated or (board and not nonempty):
        raise Malformed
    return name


def parse_unif(stream, size):
    if size < 32:
        raise Malformed
    stream.seek(32)
    seen = set()
    name = None
    timing = UNSPECIFIED
    has_prg = False
    while stream.tell() < size:
        chunk = read_exact(stream, 8)
        kind = chunk[:4]
        length = int.from_bytes(chunk[4:], "little")
        end = stream.tell() + length
        if end > size:
            raise Malformed
        chip = kind[:3] in {b"PRG", b"CHR"}
        if chip or kind in {b"MAPR", b"TVCI", b"MIRR", b"BATR", b"NAME", b"DINF"}:
            if kind in seen:
                raise Malformed
            seen.add(kind)
        if chip:
            if kind[3] not in b"0123456789ABCDEF":
                raise Malformed
            has_prg |= kind[:3] == b"PRG" and length > 0
        elif kind == b"MAPR":
            name = read_unif_string(stream, length, board=True)
        elif kind == b"NAME":
            read_unif_string(stream, length)
        elif kind == b"TVCI":
            if length != 1 or (value := read_exact(stream, 1)[0]) > 2:
                raise Malformed
            timing = TIMINGS[value]
        elif kind == b"MIRR":
            if length != 1 or read_exact(stream, 1)[0] > 5:
                raise Malformed
        elif kind == b"BATR" and length != 1:
            raise Malformed
        elif kind == b"DINF" and length != 204:
            raise Malformed
        stream.seek(end)
    if b"MAPR" not in seen or not has_prg:
        raise Malformed

    canonical = name or ""
    if canonical.startswith(UNIF_PREFIXES):
        canonical = canonical[4:]
    mapper, submapper = UNIF_EXACT_BOARDS.get(name, UNIF_BOARDS.get(canonical, (None, None)))
    audio = {"SUNSOFT-5B": True, "SUNSOFT-FME-7": False}.get(name)
    famicom_board = mapper is not None and name.startswith("HVC-")
    console = "Famicom" if famicom_board or (audio and timing != "PAL") else "NES"
    return cartridge("UNIF", mapper, submapper, timing, console, audio=audio)


def parse_disk(stream, raw, size):
    if raw.startswith(b"FDS\x1a"):
        if len(raw) != 16 or not raw[4] or any(raw[5:]) or size != 16 + raw[4] * 65_500:
            raise Malformed
        kind = "FDS (headered)"
    else:
        matches = []
        for side_size, offset, container in (
            (65_500, 56, "FDS (headerless)"),
            (65_536, 58, "QD"),
        ):
            if size >= side_size and size % side_size == 0:
                stream.seek(offset)
                if read_exact(stream, 1) == b"\x02":
                    matches.append(container)
        if len(matches) != 1:
            raise Malformed
        kind = matches[0]
    return Media(kind, "FDS", console="Famicom")


def classify(stream, size):
    raw = stream.read(16)
    if raw.startswith(b"NES\x1a"):
        return parse_ines(raw, size)
    if raw.startswith(b"UNIF"):
        return parse_unif(stream, size)
    if raw.startswith((b"FDS\x1a", DISK_ID)):
        return parse_disk(stream, raw, size)
    if raw.startswith(b"NESM\x1a"):
        return Media("NSF", "NSF / Music")
    if raw.startswith(b"NSFE"):
        return Media("NSFe", "NSF / Music")
    return Media("Headerless / Unknown", "Unknown / Malformed")


def scan_error(error):
    raise error


def scan(root):
    if not stat.S_ISDIR(root.lstat().st_mode):
        raise NotADirectoryError
    flags = os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
    flags |= getattr(os, "O_BINARY", 0)
    for directory, dirs, files in os.walk(root, followlinks=False, onerror=scan_error):
        dirs.sort()
        for filename in sorted(files):
            path = Path(directory) / filename
            if path.suffix.lower() not in EXTENSIONS:
                continue
            try:
                if not stat.S_ISREG(path.lstat().st_mode):
                    continue
                with os.fdopen(os.open(path, flags), "rb", buffering=0) as stream:
                    status = os.fstat(stream.fileno())
                    if stat.S_ISREG(status.st_mode):
                        yield classify(stream, status.st_size)
            except (OSError, Malformed, UnicodeDecodeError):
                yield Media("Malformed", "Unknown / Malformed")


def report(media):
    counts = {
        "containers": Counter(),
        "mappers": Counter(),
        "submappers": Counter(),
        "timings": Counter(),
        "consoles": Counter(),
        "tiers": Counter(dict.fromkeys(TIERS, 0)),
        "mapper_69_audio": Counter(),
    }
    total = dirty = implemented_tier_2 = 0
    for item in media:
        total += 1
        dirty += item.dirty
        counts["containers"][item.container] += 1
        counts["timings"][item.timing] += 1
        counts["consoles"][item.console] += 1
        counts["tiers"][item.tier] += 1
        implemented_tier_2 += item.tier == "Tier 2" and item.mapper in IMPLEMENTED_TIER_2
        if item.mapper is not None:
            counts["mappers"][str(item.mapper)] += 1
            submapper = item.submapper if item.submapper is not None else UNSPECIFIED
            counts["submappers"][f"{item.mapper}:{submapper}"] += 1
        if item.mapper_69_audio is not None:
            counts["mapper_69_audio"][item.mapper_69_audio] += 1

    def coverage(count):
        return {"count": count, "percent": round(100 * count / total, 2) if total else 0.0}

    return {
        "total": total,
        "dirty_ines": coverage(dirty),
        "implemented_tier_2": coverage(implemented_tier_2),
        "tier_1_total": coverage(sum(counts["tiers"][tier] for tier in TIERS[:2])),
        **{
            section: {label: coverage(count) for label, count in sorted(buckets.items())}
            for section, buckets in counts.items()
        },
    }


class CensusArguments(argparse.ArgumentParser):
    def error(self, message):
        # Argument parser diagnostics can include a supplied path verbatim.
        self.exit(2, "Invalid census arguments. Use --help for usage.\n")


def main(argv=None):
    parser = CensusArguments(prog="nes_census", description=__doc__)
    parser.add_argument("--dir", help="directory to scan (defaults to TOP_NES_SET_DIR)")
    parser.add_argument("--json", action="store_true", help="print the aggregate report as JSON")
    args = parser.parse_args(argv)
    root = args.dir if args.dir is not None else os.environ.get("TOP_NES_SET_DIR")
    if not root:
        parser.exit(2, "Set TOP_NES_SET_DIR or provide --dir.\n")
    try:
        results = report(scan(Path(root)))
    except (OSError, ValueError, RecursionError):
        parser.exit(2, "Could not scan the census directory.\n")

    if args.json:
        print(json.dumps(results, indent=2))
    else:
        print(f"Total files: {results['total']}")
        for label, values in results.items():
            if label == "total":
                continue
            print(label.replace("_", " ").capitalize())
            if label in {"dirty_ines", "tier_1_total", "implemented_tier_2"}:
                print(f"  {values['count']} ({values['percent']:.2f}%)")
            else:
                for category, row in values.items():
                    print(f"  {category}: {row['count']} ({row['percent']:.2f}%)")


if __name__ == "__main__":
    main()
