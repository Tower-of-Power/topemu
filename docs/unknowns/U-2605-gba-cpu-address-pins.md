---
system: gba
component: bus trace
question: "Which address bits and transfer-size signals are visible on AGB during internal cycles, unaligned data requests, and an odd LDRSH?"
impact: unrated
impact_note: "A byte versus a halfword can affect I/O behaviour and external timing, even if the architectural value matches."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2605 — CPU address signals

- System — `gba`
- Impact — medium
- Source keys and contract — [S-GBA-CPU #464](../../crates/top-arm/src/armv4t.rs#game-boy-advance-s-gba-cpu-464), [GBA references](../../crates/top-arm/src/armv4t.rs#gba-references)

## Question

Which address bits and transfer-size signals are visible on AGB during internal cycles, unaligned data requests, and an odd LDRSH?

## Why it matters

A byte versus a halfword can affect I/O behaviour and external timing, even if the architectural value matches.

## What the references say

G8 documents the pipelined address and control signals. G1 issues an odd byte for LDRSH and leaves internal address unmodelled. G2 carries a signed halfword mode into its memory manager.

## How it could be settled

Compare the idle phase address and low address/size signals on a hardware trace, or time odd LDRSH on a region with distinguishable access behaviour.

## Current implementation choice

Use the next address as trace metadata for I. Issue the G1 byte request for odd LDRSH and keep logical address separate from physical lane alignment.
