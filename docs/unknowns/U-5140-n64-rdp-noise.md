---
system: n64
component: RDP noise source
question: "Which generator gives the noise of the colour combiner, the dither and the alpha comparison, and when does it advance?"
impact: low
impact_note: "the noise pattern on screen differs; nothing else depends on it"
filed_from: "[RDP specification](../../crates/top-rdp/src/lib.rs) (R-SPEC-RDP-PIPE)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5140 — RDP noise generator

## What is known

The combiner takes three noise bits, placed at bits 8..6 with bit 5 set. The colour dither takes three bits for each channel, the alpha dither three bits, and the alpha comparison eight. The software reference renderer uses the generator of a C library with an arbitrary seed.

## Current code path

`dither.rs` in `top-rdp` has a linear congruential generator of our own. It advances once for each pixel, and once more when the alpha comparison uses noise. Its value is saved, so a replay gives the same picture.

## How to settle

A test on the console that draws the combiner noise to memory, long enough to find the period and the taps.
