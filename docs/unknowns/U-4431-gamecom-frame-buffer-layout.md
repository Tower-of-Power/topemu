---
system: gamecom
component: "Video RAM"
question: "How is a frame laid out in the Game.com video RAM: orientation, bit order, bits per pixel and page selection?"
impact: resolved
impact_note: "every picture"
filed_from: "[Game.com board](../../crates/top-gamecom/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4431 — Frame-buffer layout

- **Question** — How is a frame laid out in the Game.com video RAM: orientation, bit order, bits per pixel and page selection?
- **Why it matters** — Without it no picture can be drawn.
- **What the references say** — Sharp's SM8521 data sheet (p. 34) gives four pixels in a byte with the first in the high bits, lines of 160 or 200 dots, and pages at `A000h` and `C000h`. The CPU can only write video RAM (p. 20). MAME (commit `43299ee947b3`) shows the lines as 200 columns of 40 bytes, top pixel first.
- **How it could be settled** — Answered by the data sheet and MAME together. A test program on a console would confirm it.
- **Current implementation choice** — `LcdControl::column` decodes the 40-byte layout. `LcdControl::line_len` gives the line length to the copy unit.
