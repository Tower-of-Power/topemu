---
system: lynx
component: "Suzy sprite geometry"
question: "Do hardware flips use logical or physical directions for size accumulator seeds, and which position bits feed clipping?"
impact: medium
impact_note: "Flip, quadrant origin and coordinate width"
filed_from: "[Atari Lynx Suzy spec](../../crates/top-suzy/src/lib.rs) (issue #382) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2235 — Flip, quadrant origin and coordinate width

- System — `lynx`
- Impact — medium
- Source keys and contract — Suzy specification (`crates/top-suzy/src/lib.rs`), S-LYNX-SUZY #382, M-LYNX epic #370

## Question

Do hardware flips use logical or physical directions for size accumulator seeds, and which position bits feed clipping?

## Why it matters

Flipped, subpixel and distant sprites may move by a pixel or enter the visible window incorrectly.

## What the references say

Gearlynx (29d44b8045c45575d1b587188a3d3d2b8dc56ea9, src/suzy.cpp:433–455 and src/suzy_inline.h:1826–1837,1886–1907,2187–2206) applies signed 16-bit offsets and chooses seeds before flips. Felix (f5a9cda3d056ac5484fc0a3600dae4d574c62dc9, libFelix/SuzyProcess.hpp:318–339,352–379) seeds from flipped direction. The period materials describe both a large logical world and a 512 × 512 programming region.

## How it could be settled

Use asymmetric quadrants, fractional sizes and offsets, all start/flip combinations and signed coordinates around $00FF/$0100/$01FF/$0200 and $7FFF/$8000. Compare output masks.

## Current implementation choice

Adopt signed rebased 16-bit coordinates, pre-flip size seeds and first-quadrant-relative physical origin adjustment.
