---
system: gamecom
component: "SM8521 DMA"
question: "How long does a DMA block copy take on the SM8521, and does the processor stop for it?"
impact: medium
impact_note: "speed of every screen that is drawn with block copies"
filed_from: "[SM8521 peripherals](../../crates/top-sm8521/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4433 — Duration of a DMA block copy

- **Question** — How long does a DMA block copy take on the SM8521, and does the processor stop for it?
- **Why it matters** — Titles draw most of the picture with block copies, so the frame rate depends on it.
- **What the references say** — MAME (commit `43299ee947b3`) starts a requested copy only while the core is in HALT, runs all of it at once and charges no time. Its comments say that the manual does not settle which bit of the page register selects the source page, or what happens when a block passes the end of the source or the destination.
- **How it could be settled** — The SM8521 datasheet, or a timer-based test program on a console.
- **Current implementation choice** — `Dma::run` copies the whole block when the board calls it and returns the number of pixels, so that the board can charge a time later. Offsets wrap inside the page, as in MAME.
