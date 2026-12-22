---
system: tdo
component: "CEL source rows"
question: "How do the row length, EOL, SKIPX and LRFORM interact across all source depths?"
impact: medium
filed_from: "[MADAM spec](../../crates/top-madam/src/lib.rs) (issue #439)"
---
# U-1029 — Packed row boundaries and low-depth LRFORM

- **Question** — How do the row length, EOL, SKIPX and LRFORM interact across all source depths?
- **Why it matters** — Row-length and skip limits control pixel alignment in clipped and interleaved masks.
- **What the references say** — Opera Hardware Specification §§3.6.3 and 3.7.2 details unpacking and the documented 16-bpp row-pair path. Opera opera_madam.c:1668–1698,2016–2050,2509–2596 handles bit skips and low-depth LRFORM. The period material is official design or board evidence. Emulator-only details are single-source behavior pending a board trace. See the [MADAM spec](../../crates/top-madam/src/lib.rs) for section and line citations. [Opera hardware specification](https://3dodev.com/_media/documentation/hardware/opera/opera_-_specification_1993-08-18_.pdf), [pinned Opera](https://github.com/libretro/opera-libretro/tree/ad9d717a44076282f059830ddf52f716bbd844d2/libopera), [pinned MAME](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/misc).
- **How it could be settled** — Draw distinct row masks for each depth. End streams at a final opcode or partial sample exactly at the DMA row bound, and vary SKIPX with an unpacked paired-row source.
- **Current implementation choice** — Keep official packed and 16-bpp formats. Use Opera for low-depth LRFORM pending proof. The crate currently contains the specification only.
