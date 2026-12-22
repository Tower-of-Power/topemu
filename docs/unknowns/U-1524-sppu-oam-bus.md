---
system: snes
component: "S-PPU1/S-PPU2"
question: "What effective OAM byte and pair phase apply while the evaluator changes entry, after its final match, and while the row fetcher replaces position and attribute samples?"
impact: medium
impact_note: "sprite flags and corruption during display."
---
# U-1524 — OAM redirection and irregular OBJ selection

Confidence: unknown. Filed from [S-SNES-PPU #808](https://github.com/Tower-of-Power/topemu/issues/808). Source pins and confidence for the baseline are in the [S-PPU specification](../../crates/top-sppu/src/lib.rs).

## Question

What effective OAM byte and pair phase apply while the evaluator changes entry, after its final match, and while the row fetcher replaces position and attribute samples?

## Why it matters

A rendering-time write can change the next line’s size bits, position or tile and therefore its collision with OBJ limits.

## What the references say

Mesen2 reads byte 0 of its current entry and redirects writes into the corresponding high-table group (`Core/SNES/SnesPpu.cpp:1690–1701,1751–1766,1928–1958`). ares redirects using the CPU byte phase and table select (`ares/sfc/ppu/io.cpp:31–44`). MAME directs unsafe writes to $218 (`src/devices/video/snes_ppu.cpp:1568–1605`). Mesen2 and ares also differ on interlaced V-flip parity (`Core/SNES/SnesPpu.cpp:724–754`, `ares/sfc/ppu/object.cpp:106–125`).

## How it could be settled

Use distinct low/high bytes per sprite, change OAMADD independently of the scan, and sweep both byte phases across rejected and accepted entries, HBlank and the last visible line. Include interlaced rectangular OBJ at both parities.

## Current implementation choice

Stage 1 has no logic. The stable visible fixture selects the Mesen2 high-table redirect and byte-zero read.
