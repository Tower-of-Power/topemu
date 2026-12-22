---
system: tdo
component: "VDL DMA"
question: "Which VDL entry and palette bank are active at each force, link and count boundary?"
impact: high
filed_from: "[MADAM spec](../../crates/top-madam/src/lib.rs) (issue #439)"
---
# U-1040 — VDL zero persistence, fetch phase and control latches

- **Question** — Which VDL entry and palette bank are active at each force, link and count boundary?
- **Why it matters** — Per-line VDL and palette tricks depend on exactly which entry is active at a scanline.
- **What the references say** — Opera Hardware Specification §§3.15.5–3.15.7 describes the prefetch and CLUT banks. Opera opera_vdlp.c:170–200,826–895 holds zero persistence. MAME 3do_madam.cpp:635–733 follows links immediately on zero and lacks relative/previous-pointer handling. The period material is official design or board evidence. Emulator-only details are single-source behavior pending a board trace. See the [MADAM spec](../../crates/top-madam/src/lib.rs) for section and line citations. [Opera hardware specification](https://3dodev.com/_media/documentation/hardware/opera/opera_-_specification_1993-08-18_.pdf), [pinned Opera](https://github.com/libretro/opera-libretro/tree/ad9d717a44076282f059830ddf52f716bbd844d2/libopera), [pinned MAME](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/misc).
- **How it could be settled** — Use numbered color bars for relative and absolute links, counts 0/1/max, 34+ optional words, independent previous pointer, and writes across forced-load phase. Observe the serial bus and RGB output.
- **Current implementation choice** — Use Opera's software-visible count/link baseline where unresolved and retain the vendor's separate transfer and display latches. The crate currently contains the specification only.
