#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Generate the Atari 2600 and 7800 presentation palettes (top-tia spec, section 11).

The synthesis is the one written in the `//!` header of `crates/top-tia/src/lib.rs`
("Reproducible presentation palette"). The session crate denies floating point, so
the RGB tables are produced here once and checked in. The script asserts the two
SHA-1 fingerprints the header publishes for the synthesised NTSC and PAL tables, and
prints the SHA-256 digests that the Rust test pins.

Usage: tools/a2600_palette.py [--check]   (default writes the Rust file)
"""
import hashlib
import math
import pathlib
import sys

OUT = pathlib.Path(__file__).resolve().parent.parent / "crates/top-session/src/tia/palette_data.rs"
MARIA_NTSC_SHA1 = "89b05dc0344993d38e6bc000b32ace045eb6e220"
NTSC_SHA1 = "3a959fe9006b6b8982a712933b144c505730f5aa"
MARIA_PAL_SHA1 = "82bb6592a62f39507c28265976db638fd2fedd20"
PAL_SHA1 = "97d9e0c9e0589d58826d60cb96a9826d41993cd4"
SECAM = [0x000000, 0x2121FF, 0xF03C79, 0xFF50FF, 0x7FFF00, 0x7FFFFF, 0xFFFF3F, 0xFFFFFF]


def clamp(x):
    return max(0.0, min(1.0, x))


def luma(level):
    return 0.05 + level / 8.24


# Phase in degrees from +I towards +Q, and chroma amplitude, of NTSC hues 1 to 15.
NTSC_HUES = [
    (-34, 0.23), (-10, 0.25), (4, 0.30), (17, 0.34), (51, 0.26),
    (85, 0.19), (123, 0.18), (153, 0.22), (171, 0.23), (184, 0.23),
    (209, 0.23), (242, 0.21), (276, 0.14), (314, 0.14), (342, 0.20),
]


def ntsc():
    table = []
    for hue in range(16):
        for level in range(8):
            step = (level / 7) ** 0.801
            if hue == 0:
                y, i, q = 0.95 * step, 0.0, 0.0
            else:
                degrees, amplitude = NTSC_HUES[hue - 1]
                y, theta = 0.12 + 0.62 * step, math.radians(degrees)
                i, q = amplitude * math.cos(theta), amplitude * math.sin(theta)
            offsets = (0.956 * i + 0.621 * q, -0.272 * i - 0.647 * q, -1.106 * i + 1.703 * q)
            table.append(tuple(int(math.floor(255 * clamp(y + d))) for d in offsets))
    return table


def maria_ntsc():
    """NTSC end points of the native colours of the 7800 (top-maria, quirk 11)."""
    table = []
    for hue in range(16):
        theta = math.radians(-37 + 26.7 * (hue - 1))
        amplitude = 0.30 if hue else 0.0
        i, q = amplitude * math.cos(theta), amplitude * math.sin(theta)
        offsets = (0.956 * i + 0.621 * q, -0.272 * i - 0.647 * q, -1.106 * i + 1.703 * q)
        for level in range(8):
            table.append(tuple(int(math.floor(255 * clamp(luma(level) + d) ** 0.9)) for d in offsets))
    return table


# Phase in degrees from +U towards +V, and chroma amplitude, of PAL hues 2 to 13.
PAL_HUES = [
    (158, 0.26), (-155, 0.25), (134, 0.23), (-128, 0.22), (104, 0.20), (-92, 0.19),
    (66, 0.20), (-56, 0.22), (35, 0.24), (-30, 0.25), (12, 0.26), (-9, 0.26),
]


def pal():
    table = []
    for hue in range(16):
        for level in range(8):
            step = (level / 7) ** 0.928
            if hue in (0, 1, 14, 15):
                y, u, v = 0.92 * step, 0.0, 0.0
            else:
                degrees, amplitude = PAL_HUES[hue - 2]
                y, theta = 0.06 + 0.91 * step, math.radians(degrees)
                u, v = amplitude * math.cos(theta), amplitude * math.sin(theta)
            offsets = (1.403 * v, -0.344 * u - 0.714 * v, 1.773 * u)
            table.append(tuple(int(math.floor(255 * clamp(y + d))) for d in offsets))
    return table


def maria_pal():
    """PAL end points of the native colours of the 7800 (top-maria, quirk 11)."""
    table = []
    for hue in range(16):
        for level in range(8):
            if hue in (0, 1, 14, 15):
                u = v = 0.0
            else:
                pair = (hue - 2) // 2
                if hue % 2 == 0:
                    alpha, beta = 292.5 - 45 * pair, 148.675 - 31.3 * pair
                else:
                    alpha, beta = 270 - 45 * pair, -187.8 + 31.3 * pair
                u, v = 0.25 * math.sin(math.radians(alpha)), 0.25 * math.sin(math.radians(beta))
            offsets = (1.403 * v, -0.344 * u - 0.714 * v, 0.714 * u)
            table.append(tuple(int(math.floor(255 * clamp(luma(level) + d) ** 1.2)) for d in offsets))
    return table


def flat(table):
    return bytes(channel for rgb in table for channel in rgb)


def rows(table):
    return "".join(f"    [0x{r:02X}, 0x{g:02X}, 0x{b:02X}],\n" for r, g, b in table)


def main():
    n, p, m, mp = ntsc(), pal(), maria_ntsc(), maria_pal()
    assert hashlib.sha1(flat(n)).hexdigest() == NTSC_SHA1, "NTSC synthesis drifted"
    assert hashlib.sha1(flat(p)).hexdigest() == PAL_SHA1, "PAL synthesis drifted"
    assert hashlib.sha1(flat(m)).hexdigest() == MARIA_NTSC_SHA1, "MARIA NTSC synthesis drifted"
    assert hashlib.sha1(flat(mp)).hexdigest() == MARIA_PAL_SHA1, "MARIA PAL synthesis drifted"
    secam = [((c >> 16) & 255, (c >> 8) & 255, c & 255) for c in SECAM]
    text = f"""// SPDX-License-Identifier: MPL-2.0
// Generated by tools/a2600_palette.py from the synthesis in the top-tia header
// (section 11, "Reproducible presentation palette"). Do not edit by hand.
// Index = 8 * hue + luminance. SHA-256 of the 384 NTSC bytes:
// {hashlib.sha256(flat(n)).hexdigest()}
// SHA-256 of the 384 PAL bytes:
// {hashlib.sha256(flat(p)).hexdigest()}

pub(crate) const NTSC: [[u8; 3]; 128] = [
{rows(n)}];

pub(crate) const PAL: [[u8; 3]; 128] = [
{rows(p)}];

pub(crate) const SECAM: [[u8; 3]; 8] = [
{rows(secam)}];

/// NTSC end points of the native colours of the Atari 7800 (top-maria, quirk 11).
pub(crate) const MARIA_NTSC: [[u8; 3]; 128] = [
{rows(m)}];

/// PAL end points of the native colours of the Atari 7800 (top-maria, quirk 11).
pub(crate) const MARIA_PAL: [[u8; 3]; 128] = [
{rows(mp)}];
"""
    if "--check" in sys.argv:
        sys.exit(0 if OUT.read_text() == text else "palette_data.rs is stale")
    OUT.write_text(text)
    print("NTSC sha256", hashlib.sha256(flat(n)).hexdigest())
    print("PAL  sha256", hashlib.sha256(flat(p)).hexdigest())


main()
