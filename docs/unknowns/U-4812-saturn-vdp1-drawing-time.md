---
system: saturn
component: "VDP1 timing"
question: "How accurate is the VDP1 work budget, and which writes and end flags survive interruption?"
impact: high
impact_note: "frame pacing, draw-end interrupt, manual frame buffer change"
filed_from: "[VDP1](../../crates/top-vdp1/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4812 — VDP1 drawing time

- **Question** — How does real draw time vary with buffer depth, clipping,
  blending and bus traffic? Which dot completes on ENDR or exchange, and
  which flags and interrupt result if END coincides with exchange?
- **Why it matters** — Software polls EDSR or waits for sprite draw-end
  before reusing a buffer. Early completion can hide an overrun.
- **What the references say** — [R-05, draw budget and completion](../research/saturn/vdp1.md#u-4812-draw-budget-and-completion)
  gives a 16-clock fetch even on skip (consensus M1, Y6). Use Mednafen's
  setup, attempted-dot and fractional overhead costs and its abort without
  draw-end on exchange (single-source M2–M4, M6, M8). Ymir estimates
  clipped lengths or area. Sega warns about simultaneous END and change,
  allows about 30 clocks for ENDR and describes copying CEF to BEF on
  start (official S pp. 51–55). Both references preserve BEF on a separate
  start and stop immediately on ENDR.
- **How it could be settled** — Time equal-length lists against an SCU
  timer, varying one of skip count, span count, clipping, colour calculation,
  frame buffer depth and concurrent VRAM writes. Move END across the
  exchange and record EDSR, LOPR, COPR, draw-end and the last changed dot.
  Repeat with a forced stop and a separate PTM trigger.
- **Current implementation choice** — The board schedules one complete
  table per 16 clocks with no pixel charge. END raises the interrupt.
  Exchange cuts the list or restarts it at zero, and an independent start
  also shifts the flags (`crates/top-machine-saturn/src/devices.rs:48,461–465,527–530,625–631`,
  `crates/top-vdp1/src/draw.rs:106–148`). V1-12 owns the budget.
