---
system: a7800
component: "MARIA reset and Line RAM phase"
question: "Which latches and Line RAM cells initialize on real hardware, and at which phase do the buffers swap and clear across blanking?"
impact: medium
impact_note: "Warm reset, frame boundaries and turning DMA off can expose an extra line of foreground pixels."
filed_from: "[MARIA specification](../../crates/top-maria/src/lib.rs) (issue #572)"
---
# U-1816 — MARIA reset and Line RAM phase

**Question** — Which latches and Line RAM cells initialize on real hardware, and at which phase do the buffers swap and clear across blanking?

**Why it matters** — Warm reset, frame boundaries and turning DMA off can expose an extra line of foreground pixels.

**What the references say** — Numbered references are in the [MARIA specification](../../crates/top-maria/src/lib.rs). A7800/MAME initialize WM, palette and Line RAM to zero and DMA off \[3], \[4]. The original guide treats WM as uninitialized \[1]. A7800 changes bank at dot 28 and clears the active work buffer. js7800 flips and clears at its line origin. The 1984 gate model ties both buffers to the raster sequencer \[3], \[5], \[11].

The project's `testroms/a7800/maria-timing.s` separates the two readings: A7800 v5.2 shows the last pass of the previous field on the first visible line, TopEmu shows BACKGRND. Every later line of the picture agrees.

**How it could be settled** — Compare cold power-on with console reset and vary when the last visible object is DMA-fetched and when CTRL disables DMA. Capture the first active dots across the next field.

**Current implementation choice** — Use deterministic zeroed reset and empty buffers at the first visible line. Display the previous pass once when DMA is disabled mid-field.
