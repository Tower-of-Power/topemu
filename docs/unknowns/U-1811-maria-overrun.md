---
system: a7800
component: "MARIA DMA cutoff"
question: "Which bus slot or Line RAM write is the last one admitted at an overrun, and can the CPU wait extend into the next line?"
impact: medium
impact_note: "Overrun controls how many objects drop out and whether the following CPU kernel has time to run."
filed_from: "[MARIA specification](../../crates/top-maria/src/lib.rs) (issue #572)"
---
# U-1811 — MARIA DMA cutoff

**Question** — Which bus slot or Line RAM write is the last one admitted at an overrun, and can the CPU wait extend into the next line?

**Why it matters** — Overrun controls how many objects drop out and whether the following CPU kernel has time to run.

**What the references say** — Numbered references are in the [MARIA specification](../../crates/top-maria/src/lib.rs). A7800 checks a threshold of 430 before headers and characters, with WSYNC-style wait for an overrun. MAME uses 426. js7800 models spill and the schematic model aborts at buffer swap \[3]–\[5], \[11].

**How it could be settled** — Sweep list length by one charged dot around the physical end. Include a short/long header transition, a direct byte and each half of a wide character. Record HALT, Line RAM results by video and the next line’s CPU execution.

**Current implementation choice** — Keep complete admitted data units and the 430 threshold. Use the A7800 time-based wait below threshold and line-trigger wait at or above threshold. Raster length stays fixed.
