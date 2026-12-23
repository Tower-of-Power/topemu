---
system: pippin
component: "PowerPC 603 core"
question: "What is the granularity of the lwarx reservation address on the 603, and which events clear the reservation?"
impact: low
impact_note: "multiprocessing idioms in system software"
filed_from: "[PowerPC 603 specification](../../crates/top-ppc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5005 — Reservation granularity of lwarx

- **Question** — What is the granularity of the lwarx reservation address on the 603, and which events clear the reservation?
- **Why it matters** — Multiprocessing idioms in system software.
- **What the references say** — The architecture allows an implementation-defined granularity and lets stwcx. succeed on a different address inside it.
- **How it could be settled** — The 603 manual, instruction descriptions of lwarx and stwcx.
- **Current implementation choice** — The reservation holds the exact effective address; only stwcx. clears it.
