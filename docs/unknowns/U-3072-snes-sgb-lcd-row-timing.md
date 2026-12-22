---
system: snes
component: "ICD2 LCD row timing"
question: "When do row/bank status and same-bank data become visible at LCD edges?"
impact: medium
impact_note: "strip DMA and display transitions"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3072 — ICD2 row visibility and LCD edges

- **System** — Super NES / Super Famicom Super Game Boy and Super Game Boy 2.
- **Impact** — medium — identifies which character row the BIOS can safely DMA.
- **Source keys and contract** — [X9-SNES-SGB](../../crates/top-core/src/snes/chips/sgb.rs), quirk 2, references 1, 2, 5 and 10.

## Question

When do the row status and write bank change relative to the last pixel, HBlank and VBlank? What does a read return during a write to the same bank? Which state changes when LCDC disables and re-enables capture mid-row?

## Why it matters

Row status and bank visibility determine which character row the SNES BIOS can safely DMA without tearing or stale reads.

## What the references say

- **Mesen2** (single-source): advances at the last pixel and resets its row counter at VBlank entry.
- **ares** (single-source, diverging from Mesen2): advances at its horizontal reset and resets the row counter at the next frame.
- **Fullsnes** (single-source): warns against active-bank reads and reports the last visible row value in VBlank.

## How it could be settled

Capture ICD2/LCD pins and time S-CPU polls and burst reads around numbered strip boundaries, including LCD off/on and GB-only reset.

## Current implementation choice

Use the #951 HSync/VSync signals and the live read-bank bytes at the access cut. Record any later pin-timing corrections in the GB-side ICD2 contract as well.
