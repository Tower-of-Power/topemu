---
system: odyssey2
component: "Intel 8244 / 8245"
question: "Which horizontal counter value is the first visible pixel, which line counter value is the first visible line, and on which clock does clearing control bit 1 latch both counters?"
impact: medium
impact_note: "light-pen style reads and raster-timed code"
filed_from: "[Odyssey² research note](../research/odyssey2/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4189 — Beam registers: offset to the picture and latch moment

- **Question** — Which horizontal counter value is the first visible pixel, which line counter value is the first visible line, and on which clock does clearing control bit 1 latch both counters?
- **Why it matters** — The counters are how a program learns where the beam is. An offset error moves every mid-frame effect by the same amount.
- **What the references say** — Hardware measurements published by Boris in 2024 (`hw-measured`, single source) give the counter ranges (X from `$00` to `$E3`, Y stepping when X passes `$CE` to `$CF`, Y held at `$F7` in vertical blank), the follow polarity (`$A0` b1=1 follows, 1→0 latches, status b1 mirrors `$A0` b1), and a read-order dependency of Y on a prior read of X. They do not tie the counters to pixel positions. [MAME's video chip source](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/video/i8244.cpp) (`:258`, `:275-282`, `:340-347`, `:379-393`) matches the follow polarity, advances Y at half dot 413 (8244) or 414 (8245), and latches at the write with no X-before-Y dependency; [MAME's driver](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/mame/philips/odyssey2.cpp) (`:97-101`) notes a Philips service test cartridge that contradicts the X-before-Y dependency. [O2Hawk](https://github.com/TASEmulators/BizHawk/blob/b477505714cbfb0656f2022e3c904c007dbe2ab1/src/BizHawk.Emulation.Cores/Consoles/Magnavox/Odyssey2/PPU.cs) (`:112-123`, `:226-232`, `:321-358`) follows the older inverted wording of Boris 1998 (latches on `0→1`, reading `$A5` clears the latch and sets status b1) and steps `LY_ret` at dot 212. Pixel offset and the X-before-Y dependency remain open.
- **How it could be settled** — A test program that changes the background colour at a known counter value and a capture of the line where the change appears, plus repeating the X/Y read-order test on both an 8244 and an 8245.
- **Current implementation choice** — Free-running Y, `$A0` b1=1 follows and 1→0 latches (`hw-measured` and MAME), no dependency on X (`single-source (MAME)`).
