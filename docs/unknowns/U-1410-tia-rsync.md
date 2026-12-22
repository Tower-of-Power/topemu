---
system: a2600
component: "TIA horizontal phase"
question: "Which HSYNC and audio edges move on an RSYNC near line wrap?"
impact: medium
impact_note: short lines can shift the next sync edge and audio sample
---
# U-1410 — TIA horizontal phase

**Question** — Which HSYNC and audio edges move on an RSYNC near line wrap?

**Why it matters** — Short lines can shift PF collisions, RDY release and sample timestamps.

**What the references say** — Numbers refer to the [TIA specification](../../crates/top-tia/src/lib.rs). Towers \[9] questions reset timing. Stella \[7] leaves three clocks and advances audio separately. Gopher2600 \[10] splits alignment from reset. MAME \[5] ignores the strobe (single-source per model, medium).

**How it could be settled** — Sweep RSYNC through the last four CPU cycles, capture sync, RDY and a divide-by-two tone against the master clock, then compare with the RSYNC collision probe [16].

**Current implementation choice** — Use the three-CC tail, preserve object and audio phase and clip the row as in §3.
