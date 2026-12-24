---
system: saturn
component: "SH-2 wiring"
question: "What drives the DMA request pins of the two SH-2 processors in a Saturn?"
impact: low
impact_note: "software normally uses auto-request"
filed_from: "[board](../../crates/top-saturn/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4805 — Wiring of the SH-2 DMA request pins

- **Question** — Are DREQ0 and DREQ1 of the master and of the slave connected to a device, and if so to which one?
- **Why it matters** — A DMA channel set to external request would run or hang depending on the wiring.
- **What the references say** — The Saturn manuals consulted describe auto-request use only and do not state the wiring (unknown).
- **How it could be settled** — A schematic of a console board (plan ticket R-03); a console program that starts a channel with external request and reads its status.
- **Current implementation choice** — None. No external request is modelled.
