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
- **What the references say** — Sharp's SM8521 data sheet (p. 37) says that a copy starts when the start bit is set and the core executes HALT, and (p. 40) that bit 0 of the page register is the source page and bit 1 the destination page. The copy unit shares its clock setting with the LCD controller. No duration is given, and nothing is said about a block that passes the end of its page. MAME (commit `43299ee947b3`) runs all of a copy at once and charges no time.
- **How it could be settled** — A timer-based test program on a console.
- **Current implementation choice** — `Dma::run` copies the whole block when the board calls it and returns the number of pixels, so that the board can charge a time later. Offsets wrap inside the page, as in MAME.
