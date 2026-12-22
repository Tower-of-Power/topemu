---
system: tdo
component: "DMA arbitration"
question: "Which simultaneous requester wins a grant, and when does PBUS completion precede its last wire bit?"
impact: high
filed_from: "[MADAM spec](../../crates/top-madam/src/lib.rs) (issue #439)"
---
# U-1038 — Grant ties and PBUS serial completion

- **Question** — Which simultaneous requester wins a grant, and when does PBUS completion precede its last wire bit?
- **Why it matters** — Simultaneous requests change CPU stalls and whether a second controller request corrupts the final prior word.
- **What the references say** — Opera Hardware Specification §3.18 describes request classes but leaves CLIO tie order unfinished. Appendix notes PBUS completion can lead the serial tail. Opera opera_madam.c:1432–1486 completes inline. MAME 3do_madam.cpp:468–538 uses a timer and stages input. The period material is official design or board evidence. Emulator-only details are single-source behavior pending a board trace. See the [MADAM spec](../../crates/top-madam/src/lib.rs) for section and line citations. [Opera hardware specification](https://3dodev.com/_media/documentation/hardware/opera/opera_-_specification_1993-08-18_.pdf), [pinned Opera](https://github.com/libretro/opera-libretro/tree/ad9d717a44076282f059830ddf52f716bbd844d2/libopera), [pinned MAME](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/misc).
- **How it could be settled** — Pair PBUS with refresh, XBUS, DSPP and CEL requests. Capture address strobes, PBDCLK/in/out, MCLK and FIQ at RAM completion and wire completion.
- **Current implementation choice** — Use the documented arbiter order and retain the PBUS serial tail as separate work. The crate currently contains the specification only.
