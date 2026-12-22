---
system: a8
component: cartridge
question: "Which page appears on cold power-up for each OSS board, and what byte appears when both EPROMs are selected?"
impact: unrated
impact_note: "The startup vectors and reads from the switchable 4 KiB window depend on the result."
filed_from: "[Atari 8-bit cartridge specification](../../crates/top-cart/src/a8/mod.rs) (issue #1813)"
---
# U-3350 — OSS cold banks and simultaneous selects

## Question

Which page appears on cold power-up for each OSS board, and what byte appears when both EPROMs are selected?

## Why it matters

The startup vectors and reads from the switchable 4 KiB window depend on the result.

## What the references say

[Altirra 4.40](https://virtualdub.org/altirra.html), cartridge.cpp:456–472,1971–2065 and cartridgeimage.cpp:448–471, models specific cold banks and a bitwise AND for overlapping selects. [Atari800 cartridge.c](https://github.com/atari800/atari800/blob/c85992c782f0ba04133e437e7d676b9f409c9936/src/cartridge.c), cartridge.c:822–886,1436–1456, uses different cold selections and returns FF for overlaps. Each answer is single-source.

## How it could be settled

Cold-cycle each board with distinguishable 4 KiB pages. Read the initial two windows, then capture the data bus for all 16 CCTL low-nibble values.

## Current implementation choice

Use Altirra's cold states and bytewise AND.
