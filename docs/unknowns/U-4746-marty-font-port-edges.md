---
system: marty
component: "Video"
question: "Which character does the font port show for codes 7060h to 737Eh and for a code outside the font, and does a write to CFF97h step the row?"
impact: low
impact_note: "the line-drawing characters of row 28h and 124 rare kanji may show as other characters"
filed_from: "[#3773](https://github.com/Tower-of-Power/topemu/issues/3773)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4746 — Edges of the font port

**Question** — Which character does the font port show for codes 7060h to 737Eh and for a code outside the font, and does a write to CFF97h step the row?

**Why it matters** — The line-drawing characters of row `28h` and 124 kanji of the second level may show as other characters. A program that selects a code without a character would read another one than on the console. One that writes to `CFF97h` would read from another row.

**What the references say** — Their rule puts the kanji `7060h` to `707Eh` and the same column of `71h` to `73h` 256 KiB behind the start of the font, so both wrap to the start of the ROM, where other characters are. That comes from the rule, not from a statement in either. They agree on the other codes that the font has. For high bytes `28h` to `2Fh` Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/video/video.cpp`, `video_inline.h`) uses the rule of the kanji, wrapped in the ROM; the FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/mainboard/marty_mainboard.sv`) uses the rule of the codes below. It states that row `28h` is in the first place of each block, which no other row below `30h` uses. For low bytes below `20h` or from `80h` on they also differ in part. A write to `CFF97h` steps the row in Geartowns and does nothing in the FPGA core. Neither cites a measurement, and the public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`) do not use the port.

**How it could be settled** — Read the characters of all these codes on a console and look for them in the font ROM; write to `CFF97h` between two reads of `CFF96h`.

**Current implementation choice** — As in Geartowns. See `crates/top-marty/src/glyph.rs` and `Memory::write_font_register` in `crates/top-marty/src/memory.rs`.
