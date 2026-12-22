---
system: tdo
component: "CEL palette"
question: "Which PLUT entries are overwritten by each format, and how do reserved depth and REP8 bits read?"
impact: medium
filed_from: "[MADAM spec](../../crates/top-madam/src/lib.rs) (issue #439)"
---
# U-1030 — PLUT loads and decoder edge cases

- **Question** — Which PLUT entries are overwritten by each format, and how do reserved depth and REP8 bits read?
- **Why it matters** — Palette loads can overwrite entries reused by a following CEL, even when the current source uses fewer pens.
- **What the references say** — Opera Hardware Specification §§3.6.3.1 and 3.7.5 gives palette DMA burst sizes and the REP8 switch. Opera opera_madam.c:1189–1197,1356–1418,1507–1639 loads shorter low-depth spans and replicates linear 8 unconditionally. The period material is official design or board evidence. Emulator-only details are single-source behavior pending a board trace. See the [MADAM spec](../../crates/top-madam/src/lib.rs) for section and line citations. [Opera hardware specification](https://3dodev.com/_media/documentation/hardware/opera/opera_-_specification_1993-08-18_.pdf), [pinned Opera](https://github.com/libretro/opera-libretro/tree/ad9d717a44076282f059830ddf52f716bbd844d2/libopera), [pinned MAME](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/misc).
- **How it could be settled** — Seed 32 distinct PLUT values, load each depth with PLUTA patterns, read the whole PIP and draw a following CEL. Probe linear RGB332 under both REP8 settings and the reserved BPP codes.
- **Current implementation choice** — Use documented REP8 and valid format decode. Leave reserved modes and load-span divergences visible to the probe. The crate currently contains the specification only.
