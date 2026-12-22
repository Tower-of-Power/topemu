---
system: a5200
component: "P/M DMA control"
question: "Up to which cycle does a `GRACTL` or `VDELAY` write still affect the current line's DMA load?"
impact: low
impact_note: "very low — needs a write within a cycle or two of a player/missile DMA cycle"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1931 — `GRACTL` and `VDELAY` writes at the edge of a DMA slot

- System — `a5200`
- Impact — very low — needs a write within a cycle or two of a player/missile DMA cycle
- Source keys and contract — Altirra 4.40 `gtia.cpp:2347–2362, 3170–3195`; `crates/top-gtia/src/lib.rs` notes 6 and 25

## Question

Up to which cycle does a `GRACTL` or `VDELAY` write still affect the current line's DMA load?

## Why it matters

Only code that toggles these registers inside horizontal blank could notice.

## What the references say

Altirra applies both at the write (single-source). Nothing read states the hardware latch point.

## How it could be settled

Sweep a write across the DMA cycles of horizontal blank and check which objects load.

## Current implementation choice

Both take effect immediately and are tested at the slot.
