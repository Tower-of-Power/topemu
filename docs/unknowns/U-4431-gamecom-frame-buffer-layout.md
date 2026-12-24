---
system: gamecom
component: "Video RAM"
question: "How is a frame laid out in the Game.com video RAM: orientation, bit order, bits per pixel and page selection?"
impact: high
impact_note: "every picture"
filed_from: "[Game.com board](../../crates/top-gamecom/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4431 — Frame-buffer layout

- **Question** — How is a frame laid out in the Game.com video RAM: orientation, bit order, bits per pixel and page selection?
- **Why it matters** — Without it no picture can be drawn.
- **What the references say** — MAME (commit `43299ee947b3`) shows two bits per pixel in 200 columns of 40 bytes, top pixel in the high bits, from `A000h` or `C000h` as LCD control bit 6 selects. Its copy unit can also use lines of 50 bytes in video RAM, selected by the horizontal register, but its picture never does. The CPU reads zero from video RAM.
- **How it could be settled** — The SM8521 datasheet, or a test program on a console.
- **Current implementation choice** — `LcdControl::column` decodes the 40-byte layout. The caller of `Dma::run` passes the line length.
