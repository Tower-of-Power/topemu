---
system: intv
component: "CP1610"
question: "What is the exact machine-cycle sequence of interrupt entry and of reset?"
impact: medium
impact_note: "interrupt latency seen by every frame handler"
filed_from: "[CP1610 processor](../../crates/top-cp1610/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4310 — CP1610: interrupt request latching and entry sequence

- **Question** — What is the exact machine-cycle sequence of interrupt entry and of reset?
- **Why it matters** — The length of entry shifts every frame handler against the video timing, and the position of the acknowledge inside it decides when the video registers open.
- **What the references say** — Settled since filing: a maskable request is taken once per assertion and forgotten when the video chip ends it (the reference emulator and MAME agree). The reference emulator charges 12 cycles for entry and MAME 9, without a charge for the vector. Neither models the order of the bus phases. The General Instrument CP-1600 manual has the timing diagrams (official); they were not transcribed.
- **How it could be settled** — Transcribe the manual's interrupt and reset timing diagrams.
- **Current implementation choice** — Entry takes 12 cycles: five idle, INTAK, idle, DW, DWS, idle, IAB, idle. Reset issues IAB and an idle cycle. The totals follow the reference emulator; the order is provisional.
