---
system: lynx
component: "LCD colour calibration"
question: "How do digital channel levels map to measured light on stock I and II panels?"
impact: low
impact_note: presentation colour only
filed_from: "[Atari Lynx board I/O specification](../../crates/top-core/src/lynx/mod.rs) (issue #386) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2268 — Stock LCD colour palette calibration

- System — `lynx`
- Impact — low
- Source keys and contract — [Atari Lynx board I/O specification](../../crates/top-core/src/lynx/mod.rs), S-LYNX-IO #386, M-LYNX epic #370

## Question

What chromaticity and luminance do the 16 digital levels per channel yield on stock I and II LCDs? Do mixed colours require a correction beyond channel ramps?

## Why it matters

A calibrated palette affects screenshot appearance and panel authenticity. Core video timing, hashes and colour codes are independent of it.

## What the references say

The Handy hardware appendix documents the digital channel widths and placement. Gearlynx expands each nibble linearly to RGB8 (`src/lcd_screen.cpp:102–113`, pin 29d44b8). The published logic traces cannot establish gamma, gamut, luminance or per-model calibration. No measured stock-panel table was verified.

## How it could be settled

On identified stock LCDs with fixed backlight, viewing angle and contrast/bias, display a dark field, every primary level, a neutral ramp and mixed reference patches. Measure CIE XYZ or xyY and fit a presentation transform with held-out patches.

## Current implementation choice

Keep timed `$GBR` codes canonical. Use the Gearlynx linear nibble expansion (`n × 17`) in the uncalibrated RGB8 view.
