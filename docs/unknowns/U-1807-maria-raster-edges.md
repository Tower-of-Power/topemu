---
system: a7800
component: "MARIA raster and VBLANK phase"
question: "Where do the physical HBLANK, active, border and MSTAT edges fall on NTSC and PAL boards?"
impact: medium
impact_note: "Border kernels and the final displayed row depend on edge position and phase."
filed_from: "[MARIA specification](../../crates/top-maria/src/lib.rs) (issue #572)"
---
# U-1807 — MARIA raster and VBLANK phase

**Question** — Where do the physical HBLANK, active, border and MSTAT edges fall on NTSC and PAL boards?

**Why it matters** — Border kernels and the final displayed row depend on edge position and phase.

**What the references say** — Numbered references are in the [MARIA specification](../../crates/top-maria/src/lib.rs). The guide prints 262 NTSC lines, with the update and hardware reports giving 263 NTSC and 313 PAL \[1], \[2], \[6]–\[8]. A7800 schedules MSTAT at line origin. Its crop includes one more row than the MSTAT-clear and DMA windows \[3]. The 1984 gate model supplies the candidate horizontal split \[11]. The right-border result on a console confirms live output there without calibrating every edge \[12].

**How it could be settled** — Capture SYNC, BLANK, chroma and luminance along with WSYNC and MSTAT polling on NTSC and PAL boards. Sweep the edges with distinctive background, black-border and first/last active pixels.

**Current implementation choice** — Use 454 clocks and 263/313 lines. Use the A7800 MSTAT gate and active-dot origin, with the schematic-derived 27/82/25/320 dot split.
