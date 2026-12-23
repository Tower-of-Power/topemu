---
system: tdo
component: "DSPP, DAC and CD-DA clock phase"
question: "What exact DSPP execution and restart phases, serial divider settings and CD-DA input relationships occur on the supported revisions?"
impact: high
impact_note: "distinguishes per-instruction scheduling from the audio delivery deadline and preserves deterministic mix phase"
filed_from: "[board spec](../../crates/top-machine-tdo/src/board.rs) for #433"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1007 — DSPP, DAC and CD-DA clock phase

- **Question** — What exact DSPP execution and restart phases, serial divider settings and CD-DA input relationships occur on the supported revisions?
- **Why it matters** — Distinguishes per-instruction scheduling from the audio delivery deadline and preserves deterministic mix phase.
- **What the references say** — The SDK specifies 44,100 output pairs per second and an approximate 568-system-tick budget (official). The hardware specification describes audio-serial and counter-based restart. Opera applies a fixed budget per output callback and MAME models an execution clock and separate DAC cadence (single-source per model). Pinned citations are in the [board spec](../../crates/top-machine-tdo/src/board.rs).
- **How it could be settled** — Capture the audio root, word and bit clocks, DSPP program markers and CD digital audio on one synchronized acquisition. Repeat across reset and under a controlled microprogram.
- **Current implementation choice** — The board module is a documentation stub. Audit 25 MHz issue clock and separate 44.1 kHz audio cadence. DSPP qualification remains with its chip specification.
