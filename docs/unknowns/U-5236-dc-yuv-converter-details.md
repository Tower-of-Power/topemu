---
system: dc
component: "Tile accelerator"
question: "How does the YUV converter fill in chroma lines, and what does its macroblock count show at the end?"
impact: low
impact_note: "small colour differences in video, and programs that poll the count"
filed_from: "[YUV converter](../../crates/top-holly/src/yuv.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5236 — Details of the YUV converter

- **Question** — With YUV 4:2:0 input a line of U and V covers two lines of pixels. Does the converter repeat it, or filter between lines? After the last macroblock, does `TA_YUV_TEX_CNT` keep the full count or return to 0? What happens when a program changes `TA_YUV_TEX_CTRL` during a transfer?
- **What the references say** — Sega, *Dreamcast / Dev.Box System Architecture*, §3.8.1 (official): the storage address returns to the base after the last macroblock. It says nothing about the count at that point or about filtering. The converter holds one macroblock's U and V data and no line of its neighbours, so a filter could only work inside a macroblock.
- **Current implementation choice** — Lines are repeated. The count keeps its full value until the next macroblock is stored, which makes it 1. The control register is read again for every unit.
- **How it could be settled** — A console test that converts a macroblock with steep chroma steps, reads texture memory back, and reads the count after the interrupt.
