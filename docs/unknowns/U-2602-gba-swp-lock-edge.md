---
system: gba
component: bus lock
question: "At which edge does AGB acquire and release the SWP/SWPB bus lock when DMA becomes ready immediately around the read and write?"
impact: unrated
impact_note: "A split swap could expose partially committed memory to DMA."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2602 — SWP lock edge

- System — `gba`
- Impact — medium
- Source keys and contract — [S-GBA-CPU #464](../../crates/top-arm/src/armv4t.rs#game-boy-advance-s-gba-cpu-464), [GBA references](../../crates/top-arm/src/armv4t.rs#gba-references)

## Question

At which edge does AGB acquire and release the SWP/SWPB bus lock when DMA becomes ready immediately around the read and write?

## Why it matters

A split swap could expose partially committed memory to DMA.

## What the references say

ARM documents the locked pair (G8). G1 prevents DMA before the write while allowing it before the read. The public architectural vectors tag the write only and do not supply cycle counts.

## How it could be settled

Trigger DMA on either side of the swap read and watch its first transfer and the swap values. Repeat for SWPB.

## Current implementation choice

The existing core tags both data calls as locked. The GBA target uses one C-BUS0 RMW pair, with arbitration before the read and after the write.
