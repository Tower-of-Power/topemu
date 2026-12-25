---
system: odyssey2
component: "Intel 8244 / 8245"
question: "What is the priority order between sprites, characters, quads and the grid, what are the grid cell size and the screen origin of each object class, how many lines does a sprite or character row take, and what does a character draw when its running ROM pointer wraps or runs past its end?"
impact: high
impact_note: "position and stacking of every object on screen"
filed_from: "[Odyssey² research note](../research/odyssey2/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4183 — Object geometry: priority, grid cells and character rows

- **Question** — What is the priority order between sprites, characters, quads and the grid, what are the grid cell size and the screen origin of each object class, how many lines does a sprite or character row take, and what does a character draw when its running ROM pointer wraps or runs past its end?
- **Why it matters** — Every picture depends on it. A wrong origin shifts objects against the grid; a wrong priority hides the wrong object; the pointer rule decides the shape of characters placed between rows.
- **What the references say** — [Odyssey² technical specs](https://atarihq.com/danb/files/o2doc.pdf) (Boris, 1998) and the archived homebrew developer documentation (Gust) agree on the object classes, their sizes in pixels and the 9 by 8 grid (`corroborated`). The character pointer formula (eight times the character number minus half the line, modulo 512), the rule that a character ends when the low three bits of the running pointer wrap, and the blank line before a character continues into the next ROM entry are in the homebrew documentation only (`single-source`). Comparing [MAME's video chip source](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/video/i8244.cpp) (`:463-707`) and [O2Hawk](https://github.com/TASEmulators/BizHawk/blob/b477505714cbfb0656f2022e3c904c007dbe2ab1/src/BizHawk.Emulation.Cores/Consoles/Magnavox/Odyssey2/PPU.cs) (`:26-27`, `:414-920`) gives `consensus` on: 9×8 grid cells of 16×24, grid Y origin 24, horizontal lines 3 high by 18 dots long, vertical lines 2 wide (16 with fill), characters 8 dots by 2 lines per row, quad pitch 16 dots with height from the fourth character, sprite scaling (1×2 or 2×4) and half-dot shifts, and layer priority (sprites over characters/quads over grid over background). They diverge on four points, kept as `single-source (MAME)`: object X origin (`+5` in MAME vs `0` in O2Hawk), grid X origin (`13` vs `8`), the 8244 skipping characters and quads with `Y < $0E` (MAME skips; O2Hawk draws), and character/quad draw order (MAME draws quads 3→0 then characters 11→0; O2Hawk draws characters 0→11 then quads 3→0). Hardware confirmation of those four points remains open.
- **How it could be settled** — A test program that overlaps one object of each class on a known colour pattern, and one that steps a character's Y by one line across a full row; compared on hardware or against the reference emulator's picture.
- **Current implementation choice** — The reference's geometry (`single-source (MAME)` where the two diverge).
