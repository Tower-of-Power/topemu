---
system: 32xcd
component: audio levels
question: "What are the combined analog gains, filters and clipping points by board and cable path?"
impact: medium
impact_note: balance and overload
filed_from: "[32X CD composition](../../crates/top-core/src/x32cd/mod.rs) (reference 792, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0808 — 32X CD audio levels

- System — `32xcd`
- Impact — medium — balance and overload
- Source keys and contract — [composition §10](../../crates/top-core/src/x32cd/mod.rs (note 15))

## Question

What are the combined analog gains, filters and clipping points by board and cable path?

## Why it matters

A correct digital stream can mask dialogue or clip when mixed with PWM and CD audio.

## What the references say

A/ `desktop-ui/program/platform.cpp:197–233` combines resampled inputs
before final limiting. G `system.c:203–246`, P `sound/sound.c:589–619`
and M `mdconsole.cpp:447–448`, `megacd.cpp:305–306` use different
mixing paths (each `single-source`). Electrical calibration is `unknown`.

## How it could be settled

Generate isolated tones and phase-controlled sums on all five sources.
Record direct and mixed outputs at fixed loading and volume, with board,
region and cable identified. Measure gain, frequency response and overload
at each accessible point. Compare with [U-0007](U-0007-md-analog-audio-per-board.md).

## Current implementation choice

Use A’s digital contributions and final stereo limiting. Keep source-local DAC limits and avoid title-specific gain. This is an M6 specification decision. No new hack.
