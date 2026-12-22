---
system: gba
component: block loads
question: "Does empty Thumb POP/LDMIA have a load I clock, when is base write-back visible, and do the loaded PC low bits remain visible during refill?"
impact: unrated
impact_note: "The rare empty-list forms are a direct bus and pipeline conformance check."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2604 — Empty Thumb load refill

- System — `gba`
- Impact — low
- Source keys and contract — [S-GBA-CPU #464](../../crates/top-arm/src/armv4t.rs#game-boy-advance-s-gba-cpu-464), [GBA references](../../crates/top-arm/src/armv4t.rs#gba-references)

## Question

Does empty Thumb POP/LDMIA have a load I clock, when is base write-back visible, and do the loaded PC low bits remain visible during refill?

## Why it matters

The rare empty-list forms are a direct bus and pipeline conformance check.

## What the references say

G1 refills without an I clock and keeps the raw target until normal dispatch, then clears bit 0; write-back follows refill. G2 retains the idle cycle and aligns the PC. The vectors derived from G1 omit I cycles.

## How it could be settled

Use an odd PC word and measure consecutive timer values, bus fetch widths and resulting PC/base for empty and explicit-list POP.

## Current implementation choice

The current shared helper uses a normal load I clock and aligned Thumb target. The GBA target follows G1.
