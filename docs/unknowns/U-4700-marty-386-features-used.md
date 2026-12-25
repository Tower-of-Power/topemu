---
system: marty
component: "CPU"
question: "Which 80386 features do the Marty's system software and library use: paging, virtual 8086 mode, hardware task switching, debug registers? Does protected-mode code reach video memory through segment bases or page tables?"
impact: high
impact_note: "orders the processor work and decides how fast address translation must be"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4700 — 386 features the console software uses

**Question** — Which 80386 features do the Marty's system software and library use: paging, virtual 8086 mode, hardware task switching, debug registers? Does protected-mode code reach video memory through segment bases or page tables?

**Why it matters** — Orders the processor work and decides how fast address translation must be.

**What the references say** — Nothing states it. Native software runs under a 32-bit DOS extender, which makes protected mode certain and paging likely. The console's devices sit below 16 MB while the computers' sit above 2 GB, so the system software must hide the difference somewhere.

**How it could be settled** — The interpreter now has the counters described in section 3.2 of the research note behind the `census` feature. The system ROM, boot paths and a sample of titles still need to be run.

**Current implementation choice** — The processor implements every feature in the end; the census only orders the tickets.
