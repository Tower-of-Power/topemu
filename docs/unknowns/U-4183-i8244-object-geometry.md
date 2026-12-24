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
- **What the references say** — [Odyssey² technical specs](https://atarihq.com/danb/files/o2doc.pdf) (Boris, 1998) and the archived homebrew developer documentation (Gust) agree on the object classes, their sizes in pixels and the 9 by 8 grid (`corroborated`). The character pointer formula (eight times the character number minus half the line, modulo 512), the rule that a character ends when the low three bits of the running pointer wrap, and the blank line before a character continues into the next ROM entry are in the homebrew documentation only (`single-source`). Neither gives the priority order, the cell size or the origin. [MAME's video chip source](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/video/i8244.cpp) gives the full geometry: origins, row counts, pixel sizes, priority. It is written down in note 6 of the crate header.
- **How it could be settled** — A test program that overlaps one object of each class on a known colour pattern, and one that steps a character's Y by one line across a full row; compared on hardware or against the reference emulator's picture.
- **Current implementation choice** — The reference's geometry.
