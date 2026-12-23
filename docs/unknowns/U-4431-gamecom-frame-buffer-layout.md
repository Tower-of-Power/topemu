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
- **What the references say** — Community sources give 200 x 160 with four grey levels, and a third-party summary of an emulator driver gives video RAM at `A000h..DFFFh`. Two bits per pixel and two pages of 8,000 bytes are our arithmetic. Orientation, bit order and how a page is chosen are not stated anywhere read.
- **How it could be settled** — The SM8521 datasheet and a research read of the reference emulator.
- **Current implementation choice** — `FRAME_LEN` is 8,000 bytes, marked `inferred`. Nothing decodes a frame yet.
