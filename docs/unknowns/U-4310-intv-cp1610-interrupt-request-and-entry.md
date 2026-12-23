---
system: intv
component: "CP1610"
question: "Is the maskable interrupt request latched on its edge or sampled as a level, and what is the exact machine-cycle sequence of interrupt entry and of reset?"
impact: medium
impact_note: "interrupt latency seen by every frame handler"
filed_from: "[CP1610 processor](../../crates/top-cp1610/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4310 — CP1610: interrupt request latching and entry sequence

- **Question** — Is the maskable interrupt request latched on its edge or sampled as a level, and what is the exact machine-cycle sequence of interrupt entry and of reset?
- **Why it matters** — The video chip holds its request for thousands of cycles while the handler runs with interrupts still enabled. A level-sampled request would re-enter after the handler's first interruptible instruction; the cycle count of entry shifts every frame handler against the video timing.
- **What the references say** — The Intellivision Wiki states that the request is held for 3 791 cycles and that entry does not change the interrupt enable latch (single-source), which implies edge latching inside the processor (inferred). The General Instrument CP-1600 manual has the timing diagrams for interrupt and reset entry (official); they were not transcribed in the research session.
- **How it could be settled** — Transcribe the manual's interrupt and reset timing diagrams (plan ticket A3). Confirm edge latching with a probe program that leaves interrupts enabled inside its handler and counts entries per frame.
- **Current implementation choice** — The request is latched on its asserting edge and consumed when taken. Entry issues INTAK, an idle cycle, DW, DWS, an idle cycle, IAB and an idle cycle; reset issues IAB and an idle cycle. Both sequences are provisional.
