---
system: snes
component: "S-PPU1/S-PPU2"
question: "At what master-clock subphase does each bus effect meet BG map/plane reads, OBJ compare and fetch, pixel composition, HBlank and OAM reload?"
impact: high
impact_note: "same-dot write and debugger cut ordering."
---
# U-1521 — Fetch, overflow and blanking subphases

Confidence: unknown. Filed from [S-SNES-PPU #808](https://github.com/Tower-of-Power/topemu/issues/808). Source pins and confidence for the baseline are in the [S-PPU specification](../../crates/top-sppu/src/lib.rs).

## Question

At what master-clock subphase does each bus effect meet BG map/plane reads, OBJ compare and fetch, pixel composition, HBlank and OAM reload?

## Why it matters

A write or stop on a shared edge can change a pixel, the current OBJ entry or the result of a status read.

## What the references say

Mesen2 catches up through the containing dot and separates OBJ position/compare work (`Core/SNES/SnesPpu.cpp:611–795,877–936,1894–1908`). ares and bsnes v115 start output work earlier and schedule two phases per dot (`ares/sfc/ppu/main.cpp:212–221`, `bsnes/sfc/ppu/main.cpp:186–195`). [Fullsnes](https://patrickjohnston.org/ASM/ROM%20data/snestek.htm) places the VBlank OAM reload near H=10 and leaves some OBJ flag edges approximate.

## How it could be settled

Sweep map, character-base and force-blank writes in master-clock steps against known tile patterns. Capture sync, VRAM and OAM activity and timestamp STAT77, HVBJOY and the first VBlank OAM read.

## Current implementation choice

Stage 1 has no logic. Baseline ordering follows Mesen2 where its model supplies an edge.
