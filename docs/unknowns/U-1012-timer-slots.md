---
system: tdo
component: "Timer visit, cascade and slack-write semantics"
question: "How do live writes race with timer slots, and what do the fourth control bit, timer-0 carry and slack limits do on shipping chips?"
impact: high
impact_note: "timer calibration, chained counters and instruction-level interrupt traces depend on the exact tick of a visit"
filed_from: "[board spec](../../crates/top-machine-tdo/src/board.rs) for #433"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1012 — Timer visit, cascade and slack-write semantics

- **Question** — How do live writes race with timer slots, and what do the fourth control bit, timer-0 carry and slack limits do on shipping chips?
- **Why it matters** — Timer calibration, chained counters and instruction-level interrupt traces depend on the exact tick of a visit.
- **What the references say** — The vendor describes 16 four-tick slots with a programmable gap and odd timer interrupts (official design). Opera visits slots individually and masks slack to 10 bits. MAME steps a lap, masks slack to 11 bits and leaves first-timer carry open (single-source per model). Pinned citations are in the [board spec](../../crates/top-machine-tdo/src/board.rs).
- **How it could be settled** — Use a cycle-counted diagnostic to write count, control and slack around an underflow, inspect both sides of a cascaded pair and time the indexed FIQ edge.
- **Current implementation choice** — The board module is a documentation stub. Retain the documented count and reload progression and Opera's nominal slot spacing as comparison behavior.
