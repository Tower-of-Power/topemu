---
system: snes
component: "S-PPU1/S-PPU2"
question: "Which master clocks stretch the PAL long line, and when do SETINI field controls take effect for the exceptional line and field counts?"
impact: high
impact_note: "raster position and region parity."
---
# U-1520 — Raster counter exceptions and interlace sampling

Confidence: unknown. Filed from [S-SNES-PPU #808](https://github.com/Tower-of-Power/topemu/issues/808). Source pins and confidence for the baseline are in the [S-PPU specification](../../crates/top-sppu/src/lib.rs).

## Question

Which master clocks stretch the PAL long line, and when do SETINI field controls take effect for the exceptional line and field counts?

## Why it matters

Counter latches and field deadlines must stay aligned across region and interlace changes.

## What the references say

Mesen2 applies an unqualified short-line condition, lacks the PAL extension and samples field length at V=0 end (`Core/SNES/SnesPpu.cpp:95–106,412–435,554–576`). ares uses region-specific exceptions and samples the timing interlace flag at V=128 (`ares/sfc/ppu/counter/inline.hpp:19–39,61–76`). [Fullsnes](https://patrickjohnston.org/ASM/ROM%20data/snestek.htm) reports seeing H=340 on PAL and six-clock dots 323/327 in the H-latch survey. Its separate long-line description does not locate the stretched clocks.

## How it could be settled

On documented NTSC and PAL boards sweep $2137 across the final 90 master clocks of both exceptional lines, keeping the probe edge calibrated. Toggle SETINI.0 on selected lines between V=0 and the exception, then count line and field boundaries.

## Current implementation choice

Stage 1 has no logic. The spec uses the evidenced region-specific line geometry, ares’s provisional internal map of the PAL long line, and Mesen2’s sampling split.
