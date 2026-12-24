---
system: odyssey2
component: "Intel 8244 / 8245"
question: "What happens to a write to a sprite, character, quad, shape or grid register while its display-enable bit is set, does vertical blank unlock them, and what does a read return?"
impact: medium
impact_note: "programs that update objects without turning the display off"
filed_from: "[8244/8245 specification](../../crates/top-i8244/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4184 — Writes and reads of locked registers

- **Question** — What happens to a write to a sprite, character, quad, shape or grid register while its display-enable bit is set, does vertical blank unlock them, and what does a read return?
- **Why it matters** — The normal sequence is display off, write, display on. A program that skips it, or relies on vertical blank alone, sees different pictures depending on the answer.
- **What the references say** — [Odyssey² technical specs](https://atarihq.com/danb/files/o2doc.pdf) (Boris, 1998) says the object registers cannot be changed while the foreground bit is set and the grid registers while the grid bit is set, and that objects should be changed in vertical blank. the archived homebrew developer documentation (Gust) says writes to object registers are ignored, reads of character and quad registers return garbage, and that with the grid bit set "the grid is not set to the correct values" (`corroborated` for the rule, `single-source` for the effects). Neither says whether sprite shapes follow the rule or whether vertical blank unlocks anything. [MAME's video chip source](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/video/i8244.cpp) ignores locked writes, returns 0 for locked reads, never locks sprite shapes and does not unlock in vertical blank.
- **How it could be settled** — A test program that writes each register class with the bits set, inside and outside vertical blank, and reads back and displays the result. The reference emulator's rule is the interim contract.
- **Current implementation choice** — The same as the reference.
