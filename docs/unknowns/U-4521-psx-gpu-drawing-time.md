---
system: psx
component: "graphics"
question: "How long does each drawing command take, and when exactly do the ready bits of the status register change?"
impact: high
impact_note: "programs that wait for the ready bits or for the end of a list"
filed_from: "[PlayStation research note](../research/psx/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4521 — Drawing time and ready bits

- **Question** — How long does each drawing command take, and when exactly do the ready bits of the status register change?
- **Why it matters** — Software paces itself on the ready bits and on the end of the DMA transfer. Too fast or too slow drawing changes the frame rate and can break synchronisation.
- **What the references say** — `psx-spx` calls the drawing time of polygons and of transfers unknown ("DMA Channels", "DMA Transfer Rates"; `doc (psx-spx)`). DuckStation charges a time to each command and calls its figures measured on the later chip. `ref: duckstation@c5a0ba997fe9c3f2e58bf057d2f027f81c1bac32:src/core/gpu.cpp:3547-3742`. Mednafen charges other figures and calls its own base times approximate. `ref: beetle-psx-libretro@afb665d0b73fe47baac70106baf85802ac0f57a2:mednafen/psx/gpu_polygon.c:1922-1931`. Both keep the DMA request off while the chip draws.
- **How it could be settled** — Hardware tests that measure the ready bits with a timer for each primitive, size and texture mode.
- **Current implementation choice** — A command changes video memory at once and then holds the chip for the time DuckStation charges, on both generations. Both ready bits and the DMA request are off while it is held. Left out: the misses of the texture cache, the reads of a masked copy, the lines an interlaced mode skips, and the time of a copy from the CPU. A word that finds the queue full lets the chip run ahead, and the times add up.
