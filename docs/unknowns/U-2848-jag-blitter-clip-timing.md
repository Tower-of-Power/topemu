---
system: jaguar
component: "A1 clip timing and destination masks"
question: "When do the documented early or missed colour and depth clips occur, including with A2 as destination?"
impact: medium
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2848 — A1 clip timing and destination masks

- System — `jaguar`
- Impact — medium
- Source and provisional contract — [Tom blitter specification](../../crates/top-tom/src/blitter.rs), #553

## Question

When do the documented early or missed colour and depth clips occur, including with A2 as destination?

## How it could be settled

Sweep both sides of each clip boundary with DSTA2, unaligned clip widths, CLIP_A1 clear, DDA jumps and DSTWRZ. Record colour and Z separately.

## Current implementation choice

Use the deterministic pinned VJ mask and bounds checks in notes 9 and 13.
