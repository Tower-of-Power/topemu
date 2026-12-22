---
system: 32xcd
component: "capture DMA"
question: "Which fetches fail in the capture DMA case named by TB #13 and what reaches VRAM?"
impact: medium
impact_note: undefined transfers
filed_from: "[32X CD composition](../../crates/top-core/src/x32cd/mod.rs) (reference 792, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0805 — 32X CD capture DMA

- System — `32xcd`
- Impact — medium — undefined transfers
- Source keys and contract — [composition §7](../../crates/top-core/src/x32cd/mod.rs (note 12))

## Question

Which fetches fail in the capture DMA case named by TB #13 and what reaches VRAM?

## Why it matters

Treating every Word RAM transfer as corrupt would break ordinary CPU-fed streaming.

## What the references say

TB #13 p. 1 (`official`) reports undefined data for Word RAM to VRAM
capture DMA. H p. 61 (`official`) gives MD DMA precautions. A
`mcd/bus-external.cpp:38–45` delays a word and G `vdp_ctrl.c:888–896`
skips a destination (each `single-source`). Neither characterizes the
specific capture failure. Its timing and resulting values are `unknown`.

## How it could be settled

Locate a Sega capture setup description, then compare that operation
against ordinary MD DMA and CPU-fed DREQ with identical numbered data.
Sweep source alignment, 1M/2M mode, ownership and display phase. Capture
address strobes and compare first, middle and last destination words.

## Current implementation choice

Keep the warning scoped to capture. Preserve ordinary DMA and FIFO behavior and assign no invented corruption pattern. This is an M6 specification decision. No new hack.
