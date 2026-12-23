---
system: tdo
component: "Retail FIQ assertion and acknowledgment"
question: "What is the retail pin/sample edge for each source and when does an asserted level reappear after acknowledgment?"
impact: high
impact_note: "interrupt ordering affects exception vectors, timer-driven scheduling and DSPP refill"
filed_from: "[board spec](../../crates/top-machine-tdo/src/board.rs) for #433"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1010 — Retail FIQ assertion and acknowledgment

- **Question** — What is the retail pin/sample edge for each source and when does an asserted level reappear after acknowledgment?
- **Why it matters** — Interrupt ordering affects exception vectors, timer-driven scheduling and DSPP refill.
- **What the references say** — The period production design routes CLIO to FIQ and leaves IRQ unconnected, with level and edge inputs and no FIQ transition during MCLK high (official). Opera polls the combined sources on CPU execution and MAME drives the ARM FIQ input from CLIO callbacks (single-source per model). Pinned citations are in the [board spec](../../crates/top-machine-tdo/src/board.rs).
- **How it could be settled** — Capture FIQ and ARM clock while independently causing VINT, timer underflow, software pending and a persistent external request. Vary mask and acknowledgment phase, including a coincident DMA grant.
- **Current implementation choice** — The board module is a documentation stub. Use the documented source routing and enabled-pending relation. Exact tie ordering remains in #451.
