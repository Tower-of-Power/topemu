---
system: a5200
component: "GTIA write timing"
question: "On which colour clock does a CPU write to each GTIA register first change the output?"
impact: medium
impact_note: one or two colour clocks on raster effects and on collision reads near a write
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1925 — Absolute colour-clock alignment of mid-line writes

- System — `a5200`
- Impact — medium — one or two colour clocks on raster effects and on collision reads near a write
- Source keys and contract — Altirra Hardware Reference Manual pp. 156–157; Altirra 4.40 `gtia.cpp:3132–3300`; `crates/top-gtia/src/lib.rs` note 25

## Question

On which colour clock does a CPU write to each GTIA register first change the output?

## Why it matters

Raster splits, mid-line repositioning, HITCLR and collision polling depend on the exact clock.

## What the references say

The manual's cycle table (single-source) places the colour, `PRIOR`, graphics and position effects two colour clocks earlier than the Altirra 4.40 source (single-source) does, and calls the size write immediate. Atari800 (single-source) uses a third set of delays.

## How it could be settled

A test program that writes each register on a known cycle after WSYNC and measures the edge against playfield pixels on hardware, on more than one machine.

## Current implementation choice

Follow the Altirra source: first affected clock `2c + d` with the values of note 25.
