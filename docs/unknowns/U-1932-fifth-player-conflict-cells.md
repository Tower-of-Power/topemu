---
system: a5200
component: "Fifth-player priority"
question: "What does hardware show when the fifth player suppresses or is suppressed under conflicting priority bits?"
impact: low
impact_note: "conflicting `PRIOR` values combined with the fifth player"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1932 — Fifth-player priority cells where the manual table differs

- System — `a5200`
- Impact — low — conflicting `PRIOR` values combined with the fifth player
- Source keys and contract — Altirra Hardware Reference Manual pp. 151–152; Altirra 4.40 `gtiatables.cpp:87`; `crates/top-gtia/src/lib.rs` notes 9 and 11

## Question

What does hardware show when the fifth player suppresses or is suppressed under conflicting priority bits?

## Why it matters

It changes the colour of overlapping missiles in unusual priority settings.

## What the references say

The equations printed on p. 151, which the Altirra source also builds, disagree with Table 16 on p. 152 in seven cells. They are: fifth player with `P2/P3` at `PRIOR` 0101 and 1100; with `P0/P1` and `P2/P3` at 1100; with `PF0/PF1` at 1010, 1100 and 1110; and with `PF0/PF1` and `P0/P1` at 1100.

## How it could be settled

A test screen that shows those seven combinations on hardware.

## Current implementation choice

The equations, as the reference source does.
