---
system: pippin
component: "PowerPC 603 core"
question: "What is the granularity of the lwarx reservation address on the 603, and which events clear the reservation?"
impact: resolved
impact_note: "multiprocessing idioms in system software"
filed_from: "[PowerPC 603 specification](../../crates/top-ppc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5005 — Reservation granularity of lwarx

- **Question** — What is the granularity of the lwarx reservation address on the 603, and which events clear the reservation?
- **Why it matters** — Multiprocessing idioms in system software.
- **What the references say** — The reservation covers a 32-byte block of physical memory. stwcx. stores if any reservation exists, without comparing addresses, and clears it; a write into the block by another bus device clears it too (603e user's manual, p. 2-37 and 2-38).
- **How it could be settled** — Settled by the manual.
- **Current implementation choice** — As the manual says. `Cpu::snoop_write` is the entry for writes by other devices.
