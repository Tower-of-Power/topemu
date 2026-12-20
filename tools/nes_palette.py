#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Generate the versioned default NES presentation palettes and fixed-point composite tables.

Synthesizes the 512-entry (64 colours x 8 canonical R/G/B emphasis states) RGB888
tables for NTSC (`RP2C02G`) and PAL (`RP2C07` / `UA6538`) directly from documented
Ricoh PPU composite DAC voltage levels, 12-phase subcarrier geometry, colorburst-
normalized ACC chroma gain, emphasis attenuation phases, and Rec. 601 YIQ/YUV->sRGB
matrices. Zero third-party `.pal` files are referenced or copied.

The `top-session` crate is `#![no_std]` and `#![deny(clippy::float_arithmetic)]`,
so both the 512-entry RGB888 tables and the Q14/Q15 integer composite filter LUTs
are generated here once and checked in.

Usage: tools/nes_palette.py [--check]   (default writes palette_data.rs)
"""

from __future__ import annotations

import hashlib
import math
import pathlib
import sys

OUT = (
    pathlib.Path(__file__).resolve().parent.parent
    / "crates/top-session/src/nes_video/palette_data.rs"
)

# Documented RP2C02G composite DAC voltage levels (relative to sync = 0 V,
# 75-ohm terminated load; S-NES-PPU §10 / NESdev NTSC video reference).
LOW_LEVELS: tuple[float, float, float, float] = (0.228, 0.312, 0.552, 0.880)
HIGH_LEVELS: tuple[float, float, float, float] = (0.616, 0.840, 1.100, 1.100)
BLACK_LEVEL: float = LOW_LEVELS[1]  # $1D / $xE / $xF = 0.312 V
WHITE_LEVEL: float = HIGH_LEVELS[3]  # $20 / $30 = 1.100 V
SIGNAL_SPAN: float = WHITE_LEVEL - BLACK_LEVEL  # 0.788 V

# Emphasis transistor attenuation factor during active complementary 6-phase windows.
EMPHASIS_ATTENUATION: float = 0.746

# Automatic Chroma Control (ACC) gain normalizing RP2C02 colourburst peak-to-peak
# amplitude (HIGH[0] - LOW[0]) to the broadcast 40 IRE reference excursion.
ACC_CHROMA_GAIN: float = 0.40 * SIGNAL_SPAN / (HIGH_LEVELS[0] - LOW_LEVELS[0])

# Consumer RP2C02G NTSC demodulator hue alignment (-15 deg) vs PAL delay-line
# midpoint alignment (0 deg; alternating +/-135 deg swinging burst centered on -U).
NTSC_HUE_TINT_DEG: float = -15.0
PAL_HUE_TINT_DEG: float = 0.0

Q14_SCALE: int = 1 << 14
Q15_SCALE: int = 1 << 15


def in_color_phase(phase: int, chroma: int) -> bool:
    """Return True when the 12-phase square wave for `chroma` is high at `phase`."""
    return ((phase + chroma) % 12) < 6


def sample_voltage(color6: int, emphasis_rgb: int, phase: int) -> float:
    """Return composite voltage at subcarrier `phase` (0..11) for `(color6, emphasis_rgb)`."""
    luma = (color6 >> 4) & 0x03
    chroma = color6 & 0x0F
    if chroma >= 0x0E:
        # $xE and $xF force black level and bypass emphasis attenuation.
        return BLACK_LEVEL
    if chroma == 0x00:
        voltage = HIGH_LEVELS[luma]
    elif chroma == 0x0D:
        voltage = LOW_LEVELS[luma]
    else:
        voltage = HIGH_LEVELS[luma] if in_color_phase(phase, chroma) else LOW_LEVELS[luma]

    # Canonical normalized emphasis bits (S-NES-PPU §8):
    #   bit 0 = Red   (attenuates cyan phase 0/12 -> boosts red phase 6)
    #   bit 1 = Green (attenuates magenta phase 4 -> boosts green phase 10)
    #   bit 2 = Blue  (attenuates yellow phase 8  -> boosts blue phase 2)
    attenuated = (
        ((emphasis_rgb & 0x01) != 0 and in_color_phase(phase, 0))
        or ((emphasis_rgb & 0x02) != 0 and in_color_phase(phase, 4))
        or ((emphasis_rgb & 0x04) != 0 and in_color_phase(phase, 8))
    )
    if attenuated:
        voltage *= EMPHASIS_ATTENUATION
    return voltage


def clamp_u8(channel: float) -> int:
    """Clamp normalized `[0.0, 1.0]` channel to an 8-bit sRGB integer."""
    if channel <= 0.0:
        return 0
    if channel >= 1.0:
        return 255
    return int(round(channel * 255.0))


def synthesize_entry(
    color6: int,
    emphasis_rgb: int,
    tint_deg: float,
    use_ntsc_yiq: bool,
) -> tuple[int, int, int]:
    """Synthesize one RGB888 entry by integrating over one full 12-phase carrier cycle."""
    y_acc = 0.0
    u_acc = 0.0
    v_acc = 0.0
    for phase in range(12):
        sig = (sample_voltage(color6, emphasis_rgb, phase) - BLACK_LEVEL) / SIGNAL_SPAN
        # Reference phase 8 (colorburst) sits at 180 deg (-U) when tint_deg == 0.
        angle = math.radians(-30.0 * phase + 15.0 + tint_deg)
        y_acc += sig
        u_acc += sig * math.cos(angle) * 2.0 * ACC_CHROMA_GAIN
        v_acc += sig * math.sin(angle) * 2.0 * ACC_CHROMA_GAIN

    y = y_acc / 12.0
    u = u_acc / 12.0
    v = v_acc / 12.0

    if use_ntsc_yiq:
        # Rotate (U, V) by 33 deg to Rec. 601 (I, Q) and decode to RGB.
        cos33 = math.cos(math.radians(33.0))
        sin33 = math.sin(math.radians(33.0))
        i_val = v * cos33 - u * sin33
        q_val = v * sin33 + u * cos33
        r = y + 0.9563 * i_val + 0.6210 * q_val
        g = y - 0.2721 * i_val - 0.6474 * q_val
        b = y - 1.1070 * i_val + 1.7046 * q_val
    else:
        # Rec. 601 YUV -> RGB (PAL RP2C07 / UA6538).
        r = y + 1.13983 * v
        g = y - 0.39465 * u - 0.58060 * v
        b = y + 2.03211 * u

    return (clamp_u8(r), clamp_u8(g), clamp_u8(b))


def build_table(tint_deg: float, use_ntsc_yiq: bool) -> list[tuple[int, int, int]]:
    """Build the 512-entry table indexed by `(emphasis_rgb << 6) | color6`."""
    return [
        synthesize_entry(color6, emph, tint_deg, use_ntsc_yiq)
        for emph in range(8)
        for color6 in range(64)
    ]


def build_demod_luts() -> tuple[list[int], list[int], list[int], list[int]]:
    """Build Q14 integer carrier demodulation LUTs for NTSC (I/Q) and PAL (U/V)."""
    cos33 = math.cos(math.radians(33.0))
    sin33 = math.sin(math.radians(33.0))
    ntsc_i: list[int] = []
    ntsc_q: list[int] = []
    pal_u: list[int] = []
    pal_v: list[int] = []
    for phase in range(12):
        ntsc_angle = math.radians(-30.0 * phase + 15.0 + NTSC_HUE_TINT_DEG)
        u_ntsc = math.cos(ntsc_angle) * 2.0 * ACC_CHROMA_GAIN
        v_ntsc = math.sin(ntsc_angle) * 2.0 * ACC_CHROMA_GAIN
        ntsc_i.append(int(round((v_ntsc * cos33 - u_ntsc * sin33) * Q14_SCALE)))
        ntsc_q.append(int(round((v_ntsc * sin33 + u_ntsc * cos33) * Q14_SCALE)))

        pal_angle = math.radians(-30.0 * phase + 15.0 + PAL_HUE_TINT_DEG)
        pal_u.append(int(round(math.cos(pal_angle) * 2.0 * ACC_CHROMA_GAIN * Q14_SCALE)))
        pal_v.append(int(round(math.sin(pal_angle) * 2.0 * ACC_CHROMA_GAIN * Q14_SCALE)))
    return (ntsc_i, ntsc_q, pal_u, pal_v)


def flat_bytes(table: list[tuple[int, int, int]]) -> bytes:
    """Flatten RGB triplets into packed bytes for SHA-256 pinning."""
    return bytes(channel for rgb in table for channel in rgb)


def format_rgb_rows(table: list[tuple[int, int, int]]) -> str:
    """Format RGB triplets to match rustfmt (Edition 2024) exactly."""
    return "".join(f"    [0x{r:02X}, 0x{g:02X}, 0x{b:02X}],\n" for r, g, b in table)


def format_i16(value: int) -> str:
    """Format an `i16` literal with Rust digit grouping for pedantic clippy."""
    return f"{value:_}" if abs(value) >= 10_000 else str(value)


def format_i16_array(values: list[int]) -> str:
    """Wrap an `i16` array literal to match rustfmt (100-column max width)."""
    tokens = [f"{format_i16(value)}," for value in values]
    lines: list[str] = []
    current = "   "
    for token in tokens:
        candidate = f"{current} {token}"
        if len(candidate) > 100 and current != "   ":
            lines.append(current + "\n")
            current = f"    {token}"
        else:
            current = candidate
    if current != "   ":
        lines.append(current + "\n")
    return "".join(lines)


def render_rust() -> tuple[str, str, str]:
    """Render the deterministic Rust source and return `(source, ntsc_sha256, pal_sha256)`."""
    ntsc_table = build_table(NTSC_HUE_TINT_DEG, use_ntsc_yiq=True)
    pal_table = build_table(PAL_HUE_TINT_DEG, use_ntsc_yiq=False)
    ntsc_sha = hashlib.sha256(flat_bytes(ntsc_table)).hexdigest()
    pal_sha = hashlib.sha256(flat_bytes(pal_table)).hexdigest()

    low_raw_q14 = [int(round(v / SIGNAL_SPAN * Q14_SCALE)) for v in LOW_LEVELS]
    high_raw_q14 = [int(round(v / SIGNAL_SPAN * Q14_SCALE)) for v in HIGH_LEVELS]
    black_raw_q14 = low_raw_q14[1]
    atten_q15 = int(round(EMPHASIS_ATTENUATION * Q15_SCALE))
    ntsc_i, ntsc_q, pal_u, pal_v = build_demod_luts()

    text = f"""// SPDX-License-Identifier: MPL-2.0
// Generated by tools/nes_palette.py from documented Ricoh RP2C02G / RP2C07
// composite signal levels, 12-phase subcarrier geometry, ACC burst scaling,
// emphasis attenuation, and Rec. 601 YIQ/YUV -> sRGB matrices.
// Do not edit by hand.
//
// Index = ((emphasis_rgb as usize) << 6) | (color6 as usize), where
// emphasis_rgb uses canonical logical order (bit 0 = R, bit 1 = G, bit 2 = B).
//
// SHA-256 of the 1,536 NTSC_V1 bytes:
// {ntsc_sha}
// SHA-256 of the 1,536 PAL_V1 bytes:
// {pal_sha}

/// SHA-256 digest of the packed 1,536-byte `NTSC_V1` RGB888 table.
pub const NTSC_V1_SHA256: &str = "{ntsc_sha}";

/// SHA-256 digest of the packed 1,536-byte `PAL_V1` RGB888 table.
pub const PAL_V1_SHA256: &str = "{pal_sha}";

/// Normalized Q14 composite low DAC levels (`$0D`, `$1D`, `$2D`, `$3D`).
pub(super) const LOW_RAW_Q14: [i16; 4] = [{", ".join(format_i16(v) for v in low_raw_q14)}];

/// Normalized Q14 composite high DAC levels (`$00`, `$10`, `$20`, `$30`).
pub(super) const HIGH_RAW_Q14: [i16; 4] = [{", ".join(format_i16(v) for v in high_raw_q14)}];

/// Normalized Q14 black reference level (`$1D` / `$xE` / `$xF`).
pub(super) const BLACK_RAW_Q14: i16 = {format_i16(black_raw_q14)};

/// Q15 emphasis attenuation factor (`0.746 * 32_768`).
pub(super) const ATTEN_Q15: i16 = {format_i16(atten_q15)};

/// Q14 NTSC `I` carrier demodulation weights across subcarrier phases `0..12`.
pub(super) const NTSC_DEMOD_I_Q14: [i16; 12] = [
{format_i16_array(ntsc_i)}];

/// Q14 NTSC `Q` carrier demodulation weights across subcarrier phases `0..12`.
pub(super) const NTSC_DEMOD_Q_Q14: [i16; 12] = [
{format_i16_array(ntsc_q)}];

/// Q14 PAL `U` carrier demodulation weights across subcarrier phases `0..12`.
pub(super) const PAL_DEMOD_U_Q14: [i16; 12] = [
{format_i16_array(pal_u)}];

/// Q14 PAL `V` carrier demodulation weights across subcarrier phases `0..12`.
pub(super) const PAL_DEMOD_V_Q14: [i16; 12] = [
{format_i16_array(pal_v)}];

/// Built-in V1 NTSC (`RP2C02G`) 512-entry RGB888 presentation palette.
pub(super) const NTSC_V1: [[u8; 3]; 512] = [
{format_rgb_rows(ntsc_table)}];

/// Built-in V1 PAL (`RP2C07` / `UA6538`) 512-entry RGB888 presentation palette.
pub(super) const PAL_V1: [[u8; 3]; 512] = [
{format_rgb_rows(pal_table)}];
"""
    return (text, ntsc_sha, pal_sha)


def main() -> int:
    text, ntsc_sha, pal_sha = render_rust()
    if "--check" in sys.argv[1:]:
        if not OUT.exists():
            print(f"{OUT} is missing", file=sys.stderr)
            return 1
        if OUT.read_text(encoding="utf-8") != text:
            print(f"{OUT} is stale; run tools/nes_palette.py", file=sys.stderr)
            return 1
        return 0

    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(text, encoding="utf-8")
    print(f"NTSC_V1 sha256 {ntsc_sha}")
    print(f"PAL_V1  sha256 {pal_sha}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
