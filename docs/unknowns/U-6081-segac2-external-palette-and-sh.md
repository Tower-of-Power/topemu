---
system: arcade
component: "System C/C2 external palette and video DAC"
question: "How do the EPM5032 pixel-bus swizzle, external CRAM timing, sprite masking, and 315-5242 shadow/highlight DAC behave on System C/C2?"
impact: high
impact_note: "color accuracy, shadow/highlight levels, and Ribbit!/Twin Squash palettes"
filed_from: "[Sega Mega Drive-based arcade boards hardware research](../research/md-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6081 — System C/C2 external palette RAM, EPM5032 swizzle, and 315-5242 shadow/highlight

## Question

What are the exact EPM5032 logic equations mapping `315-5313` digital pixel-bus pins (`COLOR[5:0]`, `SPA/B`, shadow/highlight) and `315-5296` Port H onto external palette RAM address lines (both normal and `$800200` bit 2 alternate mode), how does the `315-5242` DAC compute shadow and highlight voltages, and does external color decoding change `X == 0` sprite masking or mid-scanline bank-switch visibility?

## Why it matters

Every System C/C2 frame bypasses the `315-5313`'s internal 64×9-bit CRAM and on-die DAC. *Ribbit!* and *Twin Squash* rely on alternate palette swizzle mode, and *Ribbit!* has reported sprite-masking differences between MAME and FBNeo.

## What the references say

MAME `segac2.cpp` (`7713cf7196a5f412c206117ce2c0d01320e5379f`, lines 440–577, 1810–1875, `single-source`) models 2048 × 15-bit `xBGRBBBB GGGGRRRR` RAM, shadow as `c >> 1`, and highlight as `(c >> 1) | 0x10` while explicitly asking how C2 calculates highlight, and applies a bit-swizzle in `alt_palette_mode`. FBNeo `d_segac2.cpp` (`c6e0c6995e71524e90757740645c857257cefd44`, lines 4–11, MAME-derived lineage) claims external layer mixing disables internal `X == 0` sprite masking on *Ribbit!*. Neither source provides oscilloscope measurements of the `315-5242` output or decapped EPM5032 equations.

## How it could be settled

Capture RGB analog voltages from a `315-5242` on a real System C2 PCB across all 32 RGB555 steps in normal, shadow, and highlight modes; run a small test ROM sweeping palette RAM writes, Port H switches, `$800200` bit 2 toggles, and `X == 0` sprites.

## Current implementation choice

No driver yet. Plan an additive digital pixel-bus tap (`C5..C0`, `SPA/B`, gain) on `top-vdp` and adopt MAME's 15-bit packing, EPM5032 swizzle, and shadow/highlight mapping provisionally until hardware-measured.
