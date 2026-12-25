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
- **What the references say** — [Odyssey² technical specs](https://atarihq.com/danb/files/o2doc.pdf) (Boris, 1998) says the object registers cannot be changed while the foreground bit is set and the grid registers while the grid bit is set, and that objects should be changed in vertical blank. The archived homebrew developer documentation (Gust) says writes to object registers are ignored, reads of character and quad registers return garbage, and that with the grid bit set "the grid is not set to the correct values" (`corroborated` for the rule, `single-source` for the effects). [MAME's video chip source](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/video/i8244.cpp) (`:292-322`) and [O2Hawk](https://github.com/TASEmulators/BizHawk/blob/b477505714cbfb0656f2022e3c904c007dbe2ab1/src/BizHawk.Emulation.Cores/Consoles/Magnavox/Odyssey2/PPU.cs) (`:184-286`) agree (`consensus`) that locked writes (`$00–$7F` with `$A0` b5=1, `$C0–$EF` with `$A0` b3=1) are ignored, sprite shapes (`$80–$9F`) are never locked, and vertical blank does not unlock them. They diverge on reads: MAME returns `0` (`single-source (MAME)`), O2Hawk returns the stored bytes without lock checks (`:61-139`), and Gust says garbage. Hardware behaviour on locked reads remains open.
- **How it could be settled** — A test program that writes each register class with the bits set, inside and outside vertical blank, and reads back and displays the result.
- **Current implementation choice** — The same as the reference (`single-source (MAME)` for locked reads returning `0`).
