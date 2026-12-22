---
system: snes
component: "S-PPU1/S-PPU2"
question: "What mosaic counter and held index survive a size/enable change, and which partial fetches survive force blank or a mode change?"
impact: medium
impact_note: "blank release and mosaic raster effects."
---
# U-1525 — Live mosaic and the fetch pipeline after force blank

Confidence: unknown. Filed from [S-SNES-PPU #808](https://github.com/Tower-of-Power/topemu/issues/808). Source pins and confidence for the baseline are in the [S-PPU specification](../../crates/top-sppu/src/lib.rs).

## Question

What mosaic counter and held index survive a size/enable change, and which partial fetches survive force blank or a mode change?

## Why it matters

Raster effects can resume with stale rows, wrong tile halves or a shifted block boundary on the first unblanked samples.

## What the references say

Mesen2 restarts the vertical counter on the first mosaic enable and derives horizontal position from the output cursor (`Core/SNES/SnesPpu.cpp:419–443,1004–1059,1974–1985`). With force blank it skips BG and OBJ evaluation work while advancing the reference phases (`:295–304,611–638,877–935`). ares maintains a streamed mosaic phase (`ares/sfc/ppu/background.cpp:172–211`, `mosaic.cpp:1–26`).

## How it could be settled

Sweep INIDISP and MOSAIC writes over a plane-pair and a mosaic boundary. Use unique colors in every row and tile half. Capture the first unblanked pixels on discrete and 1CHIP boards.

## Current implementation choice

Stage 1 has no logic. Preserve dependencies at cuts, use the reference for defined sampling, and track silicon recovery before claiming an exact artifact pattern.
