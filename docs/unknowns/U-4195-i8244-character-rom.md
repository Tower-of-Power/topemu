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
- **What the references say** — [Odyssey² technical specs](https://atarihq.com/danb/files/o2doc.pdf) (Boris, 1998) lists the 64 characters by name (appendix C) without their shapes. The archived homebrew developer documentation (Gust) describes 8 × 7 dot shapes addressed by a 9-bit pointer. [MAME's video chip source](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/video/i8244.cpp) (`:105-109`) loads a 512-byte dump (`charset_i8244.bin`), CRC32 `b46a3f31`, SHA-1 `415382715455b47b69401b3d60bd8f0036dd7fef`, bit 7 leftmost, shared by the 8244 and 8245 (`single-source (MAME)`). [O2Hawk](https://github.com/TASEmulators/BizHawk/blob/b477505714cbfb0656f2022e3c904c007dbe2ab1/src/BizHawk.Emulation.Cores/Consoles/Magnavox/Odyssey2/PPU.cs) (`:922-986`) embeds a 512-byte table whose digest differs: CRC32 `b4f122b1`, SHA-1 `16d88d15fda6bbca8fea8f407d0fba234b3bbc1d` (still different after bit reversal, inversion, or 1-bit shifts). Neither table's bytes are committed here.
- **How it could be settled** — Cross-check both digests against screen captures of every character from hardware (both 8244 and 8245) or an independent ROM dump verified by the owner.
- **Current implementation choice** — The chip takes the table as configuration; `top-odyssey2` names the reference dump's SHA-1 (`415382715455b47b69401b3d60bd8f0036dd7fef`). No ROM bytes are included in the repository.
