---
system: arcade
component: "CoJag Actel A1010B lightgun capture"
question: "What clock drives the A1010B lightgun H/V counters, how does X^0x1FF align to TOM HC/VC, and when do IN3 data-valid bits assert and clear?"
impact: high
impact_note: "Area 51 and Maximum Force aiming, calibration, and offscreen reload"
filed_from: "[Atari CoJag hardware research](../research/cojag/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6150 — Actel A1010B lightgun H/V counter timing and data-valid latch semantics

## Question

Which clock drives the `Actel A1010B` lightgun horizontal counter (TOM `VCLK` at 14.318181 MHz or `VCLK / 2`), what horizontal origin produces the 9-bit complemented value `(beamx ^ 0x1FF)` read at `GPIO2` (`+00` P2 / `+04` P1), what CRT luminance/flash condition triggers an optical hit, and when do the active-low gun data-valid bits (`IN3` bits 16 and 17 at `+08`) assert and reset (on `GPIO2` read, on VSYNC, or per trigger)?

## Why it matters

*Area 51*, *Maximum Force*, and *Duo* are dedicated lightgun games whose calibration screen, hit registration, and offscreen reload depend on accurate beam-latched coordinates and valid-bit suppression when aiming away from the screen.

## What the references say

M1 46, 170, 1315–1339 and M3 196–205, 749–770 (`single-source (MAME)`) return `(beamy << 16) | (beamx ^ 0x1FF)` directly from the screen's visible area with empirical crosshair factors (`320 / (320 - 14)` in X, `239 / 240` in Y) and keep `IN3` bits 16–17 fixed low (`IPT_CUSTOM`), without modelling optical beam latching or offscreen invalidation.

## How it could be settled

Inspect the `A1010B` (`136105-0010` / `A-22096`) and Gun Board schematics in TM-405 Chapter 5, and measure `GPIO2` `+00/+04/+08` across on-screen lit, on-screen black, and off-screen trigger pulls in the GUTS Gun Calibration screen.

## Current implementation choice

No driver yet. Plan M4 models beam-time latching against TOM's `HC`/`VC` raster window and deasserts the corresponding `IN3` valid bit when `PointerInput.offscreen` is true, exposing calibration geometry via `GunGeometry`.
