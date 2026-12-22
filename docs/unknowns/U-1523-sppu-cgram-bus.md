---
system: snes
component: "S-PPU1/S-PPU2"
question: "Which palette address is on the bus when the CPU accesses CGRAM amid main/sub composition, with transparency, overlapping layers, OBJ, Mode 7 or direct color?"
impact: high
impact_note: "active palette corruption and raster writes."
---
# U-1523 — CGRAM bus address during composition

Confidence: unknown. Filed from [S-SNES-PPU #808](https://github.com/Tower-of-Power/topemu/issues/808). Source pins and confidence for the baseline are in the [S-PPU specification](../../crates/top-sppu/src/lib.rs).

## Question

Which palette address is on the bus when the CPU accesses CGRAM amid main/sub composition, with transparency, overlapping layers, OBJ, Mode 7 or direct color?

## Why it matters

The CPU may corrupt unrelated palette data. Between half-dots, both the chosen address and which sample sees the write may change.

## What the references say

Mesen2’s ordinary BG lookups and backdrop update the address, while its OBJ and Mode 7 helpers read CGRAM without updating it (`Core/SNES/SnesPpu.cpp:938–987,1063–1099,1254–1267,2125–2148`). ares drives the address from the DAC’s palette lookup (`ares/sfc/ppu/dac.cpp:43–161`). Both agree on redirection at active clocks 88 through 1095 (`Core/SNES/SnesPpu.cpp:1637–1643`, `ares/sfc/ppu/io.cpp:47–60`).

## How it could be settled

Assign unique indices to backdrop, BG, OBJ and each screen, and sweep the second CGDATA write. Read back the full palette in blanking and record the changed word and output sample.

## Current implementation choice

Stage 1 has no logic. The baseline pins the backdrop-only contention witness and records the mixed-layer divergence.
