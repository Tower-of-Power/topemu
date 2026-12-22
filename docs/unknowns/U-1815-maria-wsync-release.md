---
system: a7800
component: "MARIA WSYNC release and NMI"
question: "When is WAIT sampled or cleared relative to PHI2 and the buffer swap, and what happens to back-to-back writes or an NMI edge while held?"
impact: medium
impact_note: "DLI raster kernels can shift a line when the final WSYNC cycle crosses a boundary."
filed_from: "[MARIA specification](../../crates/top-maria/src/lib.rs) (issue #572)"
---
# U-1815 — MARIA WSYNC release and NMI

**Question** — When is WAIT sampled or cleared relative to PHI2 and the buffer swap, and what happens to back-to-back writes or an NMI edge while held?

**Why it matters** — DLI raster kernels can shift a line when the final WSYNC cycle crosses a boundary.

**What the references say** — Numbered references are in the [MARIA specification](../../crates/top-maria/src/lib.rs). A7800 clears its wait at its next scanline callback \[3]. The updated guide and js7800 distinguish the actual write cycle from when the CPU instruction begins \[2], \[5]. The 1984 gate model ties WAIT clear to buffer swap and stopping to the following CPU read \[11].

**How it could be settled** — Sweep WSYNC write timestamps around line wrap using STA and a read-modify-write instruction. Capture RDY, HALT, PHI2 and NMI separately with no DMA, short DMA and overrun.

**Current implementation choice** — Use line-boundary release, strobe on the actual write tick and latch NMI independently of WSYNC.
