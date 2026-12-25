---
system: odyssey2
component: "Intel 8244 / 8245"
question: "What RGB values represent the sixteen colours (eight hues at two luminance levels) of the 8244 on an NTSC set and of the 8245 on a PAL or RGB set?"
impact: low
impact_note: "the exact tint of every colour"
filed_from: "[Odyssey² research note](../research/odyssey2/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4185 — Reference colour values for both chips

- **Question** — What RGB values represent the sixteen colours (eight hues at two luminance levels) of the 8244 on an NTSC set and of the 8245 on a PAL or RGB set?
- **Why it matters** — It changes the look, not the behaviour. Screenshots and golden pictures pin whatever table is chosen, so the table should be chosen once.
- **What the references say** — The archived homebrew developer documentation (Gust) names the hues, the two luminance levels and the two bit orders (red low for sprites and characters, blue low for grid and background). No documentation-class source read gives measured values for either chip. [MAME's video chip source](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/video/i8244.cpp) (`:120-143`) has a table for the chip's digital RGBI outputs (`0x00`/`0xB6` dark, `0x49`/`0xFF` bright), [MAME's driver](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/mame/philips/odyssey2.cpp) (`:269-290`) a second table partly calibrated against a console's picture, and [O2Hawk](https://github.com/TASEmulators/BizHawk/blob/b477505714cbfb0656f2022e3c904c007dbe2ab1/src/BizHawk.Emulation.Cores/Consoles/Magnavox/Odyssey2/PPU.cs) (`:988-1019`) a third pair of tables for sprites and background. None matches another (`unknown`).
- **How it could be settled** — Capture of a colour-bar test program from the composite output of an NTSC console and the RGB output of a later European model.
- **Current implementation choice** — The chip crate returns a four-bit colour index; the table is a presentation profile of the host, first version [`odyssey2-rgbi-v1`](../../crates/top-session/src/video/odyssey2.rs) (ADR-0048 section 3). It holds the calibrated values, marked provisional, and its header records the digital reading beside each of them.
