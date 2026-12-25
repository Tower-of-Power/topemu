---
system: odyssey2
component: "Intel 8244 / 8245"
question: "How many lines per frame do the 8244 and the 8245 draw exactly, is the count the same every frame, and why does the beam Y register reach `$F7` when 240 lines are active?"
impact: high
impact_note: "frame length, every per-frame cycle count and mid-screen effects keyed to the Y register"
filed_from: "[8244/8245 specification](../../crates/top-i8244/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4182 — Lines per frame and range of the beam Y register

- **Question** — How many lines per frame do the 8244 and the 8245 draw exactly, is the count the same every frame, and why does the beam Y register reach `$F7` when 240 lines are active?
- **Why it matters** — The frame length fixes how many machine cycles a program has per frame (5,973.6 or 7,904 by the nominal figures) and titles that change registers mid-screen compare against the Y register.
- **What the references say** — [Odyssey² technical specs](https://atarihq.com/danb/files/o2doc.pdf) (Boris, 1998) gives 262 lines, 22 of them vertical blank, as approximate figures. The archived homebrew developer documentation (Gust) gives 262 and 22 for NTSC and 312 and 72 for PAL (`single-source`), which leaves 240 active lines on both. [2024 measurements](https://dansdigitalarchaeology.blogspot.com/2024/04/odyssey-2-xy-position-registers.html) (Boris) found on hardware that Y is 0 at the end of vertical blank, counts up and holds `$F7` through vertical blank (`hw-measured`), which implies about 248 counted lines. No official Intel 8244/8245 data sheet was ever published for these custom parts. [MAME's video chip source](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/video/i8244.cpp) (`:65-88`, `:379-393`) uses 263 lines of 455 half dots for the 8244 and 313 of 456 for the 8245 (`single-source (MAME)`), notes that the 8245 is a slave of external sync logic during vertical blank, and clamps its `get_y_beam()` at 263 (which wraps to `$07` as a byte, diverging from the measured `$F7`). [O2Hawk](https://github.com/TASEmulators/BizHawk/blob/b477505714cbfb0656f2022e3c904c007dbe2ab1/src/BizHawk.Emulation.Cores/Consoles/Magnavox/Odyssey2/PPU.cs) (`:298-412`) uses 228 whole dots by 262 lines (NTSC) or 312 (PAL), starts vertical blank at line 240, increments its Y counter at dot 212, and resets it to 0 in vertical blank. Hardware line count and field-to-field variation remain open.
- **How it could be settled** — A console service manual timing table; a capture of the composite output with a logic analyser; a test program that logs Y against the processor's cycle counter over several frames.
- **Current implementation choice** — The reference's raster (263 × 455 on 8244, 313 × 456 on 8245); beam Y holds `$F7` as measured (`hw-measured`).
