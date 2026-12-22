---
system: gba
component: "STOP wake"
question: "Which oscillators and devices stop, which external sources wake, and what restart delay applies to each board?"
impact: medium
impact_note: "Standby software can observe frozen clocks and missed wake sources."
---
# U-2624 — STOP wake

**Question.** Which oscillators and devices stop, which external sources wake, and what
restart delay applies to each board?

**Why it matters.** Standby software can observe frozen clocks and missed wake sources.

**What the references say.** GBATEK describes oscillator stop and asynchronous wake.
NanoBoyAdvance ignores STOP; Mesen2 continues PPU/timer and wakes from keypad condition. See
the [irq header](../../crates/top-core/src/gba/irq.rs) for pinned line citations and the
confidence of the baseline.

**How it could be settled.** Capture clocks and first post-STOP instruction timing using
independently timed keypad, Game Pak and serial edges, sweeping IE/IME.

**Current implementation choice.** Pause the native clock domains and use the asynchronous
wake path specified in [U-2671](U-2671-gba-stop-wake.md).
