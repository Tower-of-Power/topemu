---
system: odyssey2
component: "Intel 8244 / 8245"
question: "What are the 512 bytes of the character ROM inside the 8244 and the 8245, and are they identical in both?"
impact: low
impact_note: "all text and most game graphics; a documented table exists, the question is its source"
filed_from: "[8244/8245 specification](../../crates/top-i8244/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4195 — Character ROM contents

- **Question** — What are the 512 bytes of the character ROM inside the 8244 and the 8245, and are they identical in both?
- **Why it matters** — Characters are most of what the library draws. The table is inside the chip, so it is neither a firmware dump nor in the documents read so far.
- **What the references say** — [Odyssey² technical specs](https://atarihq.com/danb/files/o2doc.pdf) (Boris, 1998) lists the 64 characters by name (appendix C) without their shapes. the archived homebrew developer documentation (Gust) describes 8 × 7 dot shapes addressed by a 9-bit pointer. Published tables of the shapes exist in enthusiast documentation and in emulators; the documentation-class one has not been located and read yet. [MAME's video chip source](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/video/i8244.cpp) loads a 512-byte dump, SHA-1 `415382715455b47b69401b3d60bd8f0036dd7fef`, bit 7 leftmost.
- **How it could be settled** — Locate a published table in documentation (not in an emulator's source), and cross-check it against screen captures of every character from hardware or from two emulators.
- **Current implementation choice** — The chip takes the table as configuration; `top-odyssey2` names the dump's SHA-1. Where the user gets it is a decision for the firmware page.
