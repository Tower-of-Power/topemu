---
system: tdo
component: "Memory refresh"
question: "Where does each board schedule its refresh grants and which physical rows do they select?"
impact: high
filed_from: "[MADAM spec](../../crates/top-madam/src/lib.rs) (issue #439)"
---
# U-1027 — Refresh phase and row/plane routing

- **Question** — Where does each board schedule its refresh grants and which physical rows do they select?
- **Why it matters** — Refresh stretches CPU execution and can change whether DMA or a CEL obtains a particular grant.
- **What the references say** — Opera Hardware Specification §§2.3.4, 3.18 and 3.20–3.21 describes four refresh requests per horizontal period, with alternatives and obsolete mid-line notes. The FZ-1 guide §3-1-3 identifies independent VRAM controls. The period material is official design or board evidence. Emulator-only details are single-source behavior pending a board trace. See the [MADAM spec](../../crates/top-madam/src/lib.rs) for section and line citations. [Opera hardware specification](https://3dodev.com/_media/documentation/hardware/opera/opera_-_specification_1993-08-18_.pdf), [pinned Opera](https://github.com/libretro/opera-libretro/tree/ad9d717a44076282f059830ddf52f716bbd844d2/libopera), [pinned MAME](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/misc).
- **How it could be settled** — Compare DRAM and both VRAM RAS strobes with H sync on idle and bus-loaded NTSC/PAL units. Sweep 512 and 1024 row wrap points as applicable.
- **Current implementation choice** — Use the documented refresh burst as the nominal schedule. Exact phase requires board traces. The crate currently contains the specification only.
