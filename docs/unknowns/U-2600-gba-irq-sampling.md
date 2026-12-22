---
system: gba
component: timing
question: "Which CPU-visible edge accepts or loses an IRQ when IF, IME or CPSR.I changes at the end of a stretched cycle, during DMA, or at a branch refill?"
impact: unrated
impact_note: "IRQ handlers can start an instruction earlier or later. DMA and IRQ-heavy programs can observe the difference."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2600 — IRQ and mask sampling

- System — `gba`
- Impact — medium
- Source keys and contract — [S-GBA-CPU #464](../../crates/top-arm/src/armv4t.rs#game-boy-advance-s-gba-cpu-464), [GBA references](../../crates/top-arm/src/armv4t.rs#gba-references)

## Question

Which CPU-visible edge accepts or loses an IRQ when IF, IME or CPSR.I changes at the end of a stretched cycle, during DMA, or at a branch refill?

## Why it matters

IRQ handlers can start an instruction earlier or later. DMA and IRQ-heavy programs can observe the difference.

## What the references say

NanoBoyAdvance schedules controller propagation separately and samples the previous instruction’s I latch, refreshing it on refill (G1). Mesen2 keeps line history at transfer and DMA edges (G2). ares carries the mask through its pipeline (G6). These are reference models with differing detail.

## How it could be settled

Sweep a timer assertion across a wait-stated load, a DMA burst, sequential MSR, and a taken branch. Observe the first vector fetch and saved LR for both ARM and Thumb.

## Current implementation choice

The existing step checks live I. The GBA target follows G1 and separates sampled I from the controller line.
