---
system: arcade
component: "PlayStation GPU with 2 MiB"
question: "Which commands does GP1(09).0 gate on a board with 2 MiB of video memory, and do the size limits of shapes stay at 511 lines?"
impact: medium
filed_from: "[GPU note 29](../../crates/top-psx-gpu/src/lib.rs) (#5325)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6008 — PlayStation GPU with 1024 lines

- **Question** — Which commands does GP1(09).0 gate on a board with 2 MiB of video memory, and do the size limits of shapes stay at 511 lines?
- **Why it matters** — A game that draws or shows the lower half without the bit set would lose its picture, and a tall polygon could appear or vanish.
- **What the references say** — [PSX-SPX, GPU](https://psx-spx.consoledev.net/graphicsprocessingunitgpu/) says that GP1(09).0 allows texture rows 512 to 1023, and that it may also affect the drawing area, the display area and transfers. It does not know whether GP1(05) takes such rows. It gives 1023 by 511 as the largest distance between corners, and masks for fills and copies for 512 lines only. MAME (`src/devices/video/psx.cpp` at `7713cf7196a5f412c206117ce2c0d01320e5379f`) takes ten bits for the display start and the drawing area of the later chip, does not act on GP1(09), and drops shapes from 1024 lines on for every memory size. Confidence is medium for the ten bits and low for the rest.
- **How it could be settled** — On a COH-1002C board, draw, fill, copy and display rows 512 to 1023 with GP1(09).0 clear and set, and read the memory back. Draw triangles 511, 512 and 1023 lines high, and free rectangles and fills with size bit 9 set.
- **Current implementation choice** — Fills, copies, the drawing area and the display start reach all 1024 lines with the bit clear or set. Texture pages and palettes reach the lower half only with the bit set. Shapes keep the limit of 511 lines, and free rectangles keep nine bits for the height, because the chip is of the same family as the one in consoles.
