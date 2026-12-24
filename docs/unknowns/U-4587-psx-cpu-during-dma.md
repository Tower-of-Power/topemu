---
system: psx
component: "DMA and processor"
question: "How far does the processor run while a DMA channel holds the bus?"
impact: medium
impact_note: "programs that keep working from the cache and scratchpad during a long transfer"
filed_from: "[DMA specification](../../crates/top-psx/src/dma.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4587 — The processor during a DMA transfer

- **Question** — How far does the processor run while a DMA channel holds the bus? Does an instruction-cache miss wait for the whole transfer, and when does the write queue drain?
- **Why it matters** — A program that computes from the cache and the scratchpad during a transfer finishes earlier on hardware than on a machine that stops the processor.
- **What the references say** — `psx-spx` says that the processor runs on while it uses only the cache, the scratchpad, coprocessor 0 and the geometry engine. It can also put four writes in the write queue. A bus read or a fifth write waits until the transfer ends (`doc (psx-spx)`). Both reference emulators stop the processor instead: Mednafen halts it or takes cycles from it, by channel and mode, and DuckStation adds the length of the transfer to the time the processor has spent. `ref: beetle-psx-libretro@afb665d0b73fe47baac70106baf85802ac0f57a2:mednafen/psx/dma.c:308-365`, `ref: duckstation@c5a0ba997fe9c3f2e58bf057d2f027f81c1bac32:src/core/dma.cpp:599-724`.
- **How it could be settled** — A test program that reads timer 2 from cached code during a long transfer with accesses to the scratchpad only, then with one RAM read, on hardware.
- **Current implementation choice** — The processor stops for each uninterrupted part of a transfer, as in both emulators. The family decision record keeps the rule in the order of a step, so that it can change without a new state layout.
