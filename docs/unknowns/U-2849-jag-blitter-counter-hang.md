---
system: jaguar
component: "Counter sign transitions and hung transfers"
question: "What count transitions end an inner loop, and what writes and recovery are visible during a persistent phrase hang?"
impact: medium
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2849 — Counter sign transitions and hung transfers

- System — `jaguar`
- Impact — medium
- Source and provisional contract — [Tom blitter specification](../../crates/top-tom/src/blitter.rs), #553

## Question

What count transitions end an inner loop, and what writes and recovery are visible during a persistent phrase hang?

## How it could be settled

Capture counts zero, 1, $7FFF, $8000 and $FFFF with even and odd starts in sub-byte phrase mode. Trace continued writes, active count writes and reset.

## Current implementation choice

Use notes 6 and 16 for count progression and sticky busy behavior.
