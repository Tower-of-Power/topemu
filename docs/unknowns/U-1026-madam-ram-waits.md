---
system: tdo
component: "CPU RAM timing"
question: "Which RAM transactions close the open row, and what is each resulting CPU cycle length?"
impact: high
filed_from: "[MADAM spec](../../crates/top-madam/src/lib.rs) (issue #439)"
---
# U-1026 — CPU RAM row and wait timing across access types

- **Question** — Which RAM transactions close the open row, and what is each resulting CPU cycle length?
- **Why it matters** — ARM instruction cadence and bus-contention tests depend on costs for a fetch, load or store crossing a row or direction boundary.
- **What the references say** — Opera Hardware Specification §§2.2.1 and 2.3 gives 5/2 system ticks for nonsequential/sequential RAM and a short nonsequential variant. The FZ-1 guide §3-1-2 confirms 80 ns page access. These sources leave production row wiring and interleaving timing unresolved. The period material is official design or board evidence. Emulator-only details are single-source behavior pending a board trace. See the [MADAM spec](../../crates/top-madam/src/lib.rs) for section and line citations. [Opera hardware specification](https://3dodev.com/_media/documentation/hardware/opera/opera_-_specification_1993-08-18_.pdf), [pinned Opera](https://github.com/libretro/opera-libretro/tree/ad9d717a44076282f059830ddf52f716bbd844d2/libopera), [pinned MAME](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/misc).
- **How it could be settled** — Measure MCLK, MREQ, SEQ, RAS, CAS and write enable for paired code fetches, byte and word reads/writes, SWP and alternating DRAM/VRAM sets. Sweep aligned and boundary addresses.
- **Current implementation choice** — Use period nominal timing and account for page close and arbitration at separate events. The crate currently contains the specification only.
