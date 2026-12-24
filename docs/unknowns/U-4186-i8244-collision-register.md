---
system: odyssey2
component: "Intel 8244 / 8245"
question: "When is the collision result cleared, does writing the mask clear it, does the result include the tested object itself, and do objects hidden by priority or by the display-enable bits collide?"
impact: high
impact_note: "hit detection in most of the library"
filed_from: "[8244/8245 specification](../../crates/top-i8244/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4186 — Collision result: clear moment and hidden objects

- **Question** — When is the collision result cleared, does writing the mask clear it, does the result include the tested object itself, and do objects hidden by priority or by the display-enable bits collide?
- **Why it matters** — Almost every action title reads this register once per frame. A result that clears late gives a second hit; one that clears early loses hits.
- **What the references say** — [Odyssey² technical specs](https://atarihq.com/danb/files/o2doc.pdf) (Boris, 1998) says: set the bits of the objects to test, read back a 1 for each object they collided with, valid only in vertical blank. the archived homebrew developer documentation (Gust) says to write the mask in vertical blank and read a frame later, and reads back the tested sprite's own bit together with the other object's (`single-source`). Neither states the clear moment. [MAME's video chip source](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/video/i8244.cpp) accumulates the result while the picture is drawn and clears it on a read only; writing the mask does not clear it. Hidden objects collide, disabled ones do not, and characters also meet what is lit directly to their left.
- **How it could be settled** — A test program with two overlapping sprites that reads the register several times in one vertical blank, with and without rewriting the mask, and with each display-enable combination.
- **Current implementation choice** — The same as the reference.
