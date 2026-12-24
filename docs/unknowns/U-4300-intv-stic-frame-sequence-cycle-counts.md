---
system: intv
component: "STIC frame sequence"
question: "What are the exact machine-cycle counts of the STIC frame sequence: the two access windows after the interrupt, the bus request before each card row, and the extra row under vertical delay?"
impact: high
impact_note: "raster effects, skipped rows, every timing-sensitive title"
filed_from: "[hardware research](../research/intv/hardware.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4300 — STIC frame sequence: stic frame sequence cycle counts

- **Question** — What are the exact machine-cycle counts of the STIC frame sequence: the two access windows after the interrupt, the bus request before each card row, and the extra row under vertical delay?
- **Why it matters** — Raster effects, skipped rows, every timing-sensitive title.
- **What the references say** — Settled since filing: the frame length, the end of the graphics window, the extra request that happens only with a vertical delay of zero, and the open windows of a frame without a picture. The SDK-1600 notes measured 1 416 stolen cycles without a vertical delay and 1 362 with one. The reference emulator's schedule gives 1 402 and 1 364, MAME's 1 472 and 1 362. Still open:
  1. The length of the extra request: 38 cycles (reference), a full 110 (MAME); the measurement implies 54.
  2. The first row request: cycle 3 916 (reference) or about 3 891 (MAME, marked approximate).
  3. The grant deadline: 68 cycles (reference) or about 57 (Intellivision Wiki).
  4. Which row repeats after a late grant. The reference shows the row whose request was late and repeats it next. The wiki's wording (the old buffer is drawn again) puts the repeat on the late row itself.
  5. When inside the request the twenty words are read.
  6. The effect of the horizontal delay. The reference adds one machine cycle per unit; a unit is one pixel, a quarter of a cycle.
  7. Whether the processor loses two more cycles after each request. The CP-1600 manual (§2.3) draws two idle cycles between the end of a request and the next address cycle. The SDK-1600 notes and the reference emulator give the lengths as lengths of the request signal, and the reference resumes the processor in the cycle the request ends. MAME takes a fixed 110 cycles a row off the processor. The measured totals are losses seen by a program, so they contain the wait for each grant and cannot separate the two cycles.
- **How it could be settled** — Record BUSRQ, BUSAK and the bus control lines of a console with a logic analyser over one card row: that gives the length of the request, the wait for the grant and the idle cycles after it. On a console, count cycles in a loop during the picture with every value of both delay registers, and delay the grant by a known number of cycles while the rows of the background table hold different cards.
- **Current implementation choice** — The reference emulator's schedule (D2 of the plan), release 1.0 beta 3. The words are read at the start of the request. The two idle cycles are added (ADR-0050 §4). The constants live in `Timing` and the rules in the sequencer of `top-stic`.
