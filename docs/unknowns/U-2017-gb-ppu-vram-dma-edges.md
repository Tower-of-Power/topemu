---
system: gb
component: "VRAM DMA cancellation and competing bus phases"
question: "Which cancellation count, destination rollover, invalid source latch, LCD-off grant, HALT wake and concurrent DMA/PPU byte phases are observable by revision and speed?"
impact: high
impact_note: "A wrong DMA grant shifts CPU execution"
filed_from: "[DMG/CGB PPU spec](../../crates/top-gb-ppu/src/lib.rs) (issue #755)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2017 — VRAM DMA cancellation and competing bus phases

- System — `gb`
- Impact — high
- Source keys and contract — DMG/CGB PPU specification (`crates/top-gb-ppu/src/lib.rs`), R-PPU #755, M-GB epic #742

## Question

Which cancellation count, destination rollover, invalid source latch, LCD-off grant, HALT wake and concurrent DMA/PPU byte phases are observable by revision and speed?

## Why it matters

A wrong DMA grant shifts CPU execution. A wrong overlapping byte or bank modifies tile data and may corrupt OAM too.

## What the references say

SameBoy reloads the low FF55 bits on cancellation and models PPU-address contention and OAM DMA overlap (ea667ad79aa28409f034b1fd6da7304e1844750d, Core/display.c:824–859,2108–2121, Core/memory.c:1703–1743,1887–1985, and Core/sm83_cpu.c:1640–1660). Pan Docs specifies retention of count on cancellation and identifies gaps in invalid-source and wrap evidence (728441ad545534989550d3f6c39782af43800b3b, src/VDMA.md:6–87).

## How it could be settled

Read FF55 after cancellation with a distinct remaining count and at each wrap boundary. Time CPU resume in both speeds. Compare VRAM and OAM contents with DMA overlapping all PPU fetch phases and with HALT wake immediately before or after HBlank.

## Current implementation choice

Use the reference transfer holds, readback and contention in PPU §9–10. Keep the payload cadence independent of CPU speed.
