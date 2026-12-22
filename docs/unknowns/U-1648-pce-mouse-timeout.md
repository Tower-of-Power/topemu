---
system: pce
component: "Mouse packet timing"
question: "What are the exact real mouse deadlines on SEL or CLR, and what happens to residual movement when a read times out?"
impact: medium
---
# U-1648 — Mouse packet timing

## Question

What are the exact real mouse deadlines on SEL or CLR, and what happens to residual movement when a read times out?

## Why it matters

Some software detects a mouse by scan phase and timing. Motion backlog can be lost or reported twice if the latch is wrong.

## What the references say

The PCE Controller Info notes give approximate SEL and CLR timeouts of 550 and 600 microseconds. Geargrafx and Mednafen pce use a greater-than-30,000-master-tick latch rule with no separate SEL timeout. Geargrafx explicitly latches the first packet immediately. See the pinned reference list in [the PC Engine board spec](../../crates/top-core/src/pce/board.rs).

## How it could be settled

Capture D0–D3 while varying both timings independently around their boundaries, including interrupted scans with known X/Y movement.

## Current implementation choice

Use Geargrafx startup and Geargrafx/Mednafen shift and relatch behavior.
