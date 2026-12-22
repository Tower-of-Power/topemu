---
system: tdo
component: "CEL bus timing"
question: "How many ticks elapse between each CEL fetch, pixel commit, pause request and final drain?"
impact: high
filed_from: "[MADAM spec](../../crates/top-madam/src/lib.rs) (issue #439)"
---
# U-1033 — CEL fetch, render and pause latency

- **Question** — How many ticks elapse between each CEL fetch, pixel commit, pause request and final drain?
- **Why it matters** — Busy loops, interrupt service and effect cuts depend on when work drains and which command boundaries can pause.
- **What the references say** — Opera Hardware Specification §§3.6.2–3.6.3, 3.9.1 and performance notes give 44 ticks typical setup, separate fetch groups and one paired pixel per tick as an ideal limit. Opera opera_madam.c:501–560 draws in a single call before delaying busy deassertion. The period material is official design or board evidence. Emulator-only details are single-source behavior pending a board trace. See the [MADAM spec](../../crates/top-madam/src/lib.rs) for section and line citations. [Opera hardware specification](https://3dodev.com/_media/documentation/hardware/opera/opera_-_specification_1993-08-18_.pdf), [pinned Opera](https://github.com/libretro/opera-libretro/tree/ad9d717a44076282f059830ddf52f716bbd844d2/libopera), [pinned MAME](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/misc).
- **How it could be settled** — Trace MCLK/RAS/CAS and the status port with CCBs varying alignment, palette depth, packet lengths, target readback, pause and interrupt phase.
- **Current implementation choice** — Preserve separate fetch/commit boundaries and use vendor nominal budgets. Reserve exact timing claims for traces. The crate currently contains the specification only.
