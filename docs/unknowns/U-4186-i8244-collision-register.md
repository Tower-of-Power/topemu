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
- **What the references say** — [Odyssey² technical specs](https://atarihq.com/danb/files/o2doc.pdf) (Boris, 1998) says: set the bits of the objects to test, read back a 1 for each object they collided with, valid only in vertical blank. The archived homebrew developer documentation (Gust) says to write the mask in vertical blank and read a frame later, and reads back the tested sprite's own bit together with the other object's (`single-source`). [MAME's video chip source](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/video/i8244.cpp) (`:269-273`, `:555-764`) and [O2Hawk](https://github.com/TASEmulators/BizHawk/blob/b477505714cbfb0656f2022e3c904c007dbe2ab1/src/BizHawk.Emulation.Cores/Consoles/Magnavox/Odyssey2/PPU.cs) (`:92-111`, `:906-919`) agree (`consensus`) that the result accumulates during the active picture, clears only when `$A2` is read (writing the mask does not clear it), hidden (occluded) objects collide, and disabled layers do not. They diverge on edge cases, kept as `single-source (MAME)`: MAME excludes grid-vs-grid and character-vs-character collisions and adds adjacent-left checks (characters against grid/sprites at `x-1`, non-zoomed sprites against grid at `x-1`), while O2Hawk records all distinct-class pairs at the same dot only. Hardware confirmation of those edge cases remains open.
- **How it could be settled** — A test program with two overlapping sprites that reads the register several times in one vertical blank, with and without rewriting the mask, and with each display-enable combination.
- **Current implementation choice** — The same as the reference (`single-source (MAME)` on exclusions and adjacent-left checks).
