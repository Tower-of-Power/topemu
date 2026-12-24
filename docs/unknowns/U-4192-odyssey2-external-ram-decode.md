---
system: odyssey2
component: "Console board"
question: "What does a read of external RAM at `$80–$FF` return on the base console, and what does a read return when RAM and the video chip are both selected without copy mode?"
impact: medium
impact_note: "programs that probe for add-ons, and port 1 values that select both devices"
filed_from: "[board specification](../../crates/top-odyssey2/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4192 — External RAM above `$7F` and double selection

- **Question** — What does a read of external RAM at `$80–$FF` return on the base console, and what does a read return when RAM and the video chip are both selected without copy mode?
- **Why it matters** — Add-ons and cartridge latches live at `$80–$FF`, so the base console's answer there is how a program detects them.
- **What the references say** — [Odyssey² technical specs](https://atarihq.com/danb/files/o2doc.pdf) (Boris, 1998) says 128 bytes of RAM (version 1.1 corrected the figure) and that writes to `$80–$FF` reach the Voice. the archived homebrew developer documentation (Gust) says port 1 b6 disables video chip reads and RAM writes. Neither says whether the RAM is mirrored at `$80–$FF` or what the bus carries when both devices drive it. [MAME's driver](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/mame/philips/odyssey2.cpp) ANDs the bytes of all devices that answer and returns `$FF` when none does; RAM answers reads in copy mode and is deselected by A7.
- **How it could be settled** — A test program that reads `$80–$FF` with RAM selected and `$00–$FF` with both selected; the schematic's address decoding.
- **Current implementation choice** — The same as the reference.
