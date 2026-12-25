#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Writes the filter table of crates/top-xa-adpcm/src/resample.rs.

Usage: tools/xa_resampler_coefficients.py [--check]

Row p samples a sinc with its first zero at one source sample, centred p/7 of
a source sample after the middle of the window, under a Kaiser window. Values
are Q14. The largest value of a row takes the rounding rest, so every row sums
to exactly one.
"""

import math
import pathlib
import sys

OUT = pathlib.Path(__file__).parent.parent / "crates/top-xa-adpcm/src/resample_rows.rs"
PHASES, TAPS, ONE, BETA = 7, 64, 1 << 14, 7.86


def bessel(x):
    total = term = 1.0
    for k in range(1, 60):
        term *= (x / (2 * k)) ** 2
        total += term
    return total


def row(phase):
    values = []
    for tap in range(TAPS):
        t = tap - (TAPS // 2 - 1) - phase / PHASES
        sinc = 1.0 if t == 0 else math.sin(math.pi * t) / (math.pi * t)
        inside = max(0.0, 1 - (2 * t / TAPS) ** 2)
        values.append(sinc * bessel(BETA * math.sqrt(inside)) / bessel(BETA))
    scale = ONE / sum(values)
    out = [math.floor(value * scale + 0.5) for value in values]
    out[max(range(TAPS), key=lambda i: out[i])] += ONE - sum(out)
    return out


def main():
    rows = [row(phase) for phase in range(PHASES)]
    text = "// SPDX-License-Identifier: MPL-2.0\n"
    text += "//! Written by `tools/xa_resampler_coefficients.py`; do not edit.\n\n"
    text += f"#[rustfmt::skip]\npub const ROWS: [[i16; {TAPS}]; {PHASES}] = [\n"
    for values in rows:
        text += "    [\n"
        line = "       "
        for value in values:
            if len(line) + len(f" {value},") > 100:
                text += line + "\n"
                line = "       "
            line += f" {value},"
        text += line + "\n    ],\n"
    text += "];\n"
    if "--check" in sys.argv[1:]:
        if OUT.read_text() != text:
            sys.exit(f"{OUT} is out of date")
    else:
        OUT.write_text(text)
    return rows


if __name__ == "__main__":
    main()
