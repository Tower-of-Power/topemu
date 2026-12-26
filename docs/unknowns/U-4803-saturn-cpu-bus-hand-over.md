---
system: saturn
component: "CPU bus arbitration"
question: "What gaps and tie order does the Saturn board impose between the master SH-2, slave SH-2 and SCU?"
impact: high
impact_note: "relative speed of the two processors; DMA timing against blanking"
filed_from: "[board](../../crates/top-saturn/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4803 — Cost of a CPU bus hand-over

- **Question** — How long from the last cycle to the next start in each direction? Which fresh request wins when slave and SCU coincide, and how long can each retain the bus?
- **Why it matters** — Software polls shared memory from both processors and times work against the blanking interrupts. The relative progress of the two processors is visible to it.
- **What the references say** — [R-04, CPU bus hand-over](../research/saturn/bus-costs.md#cpu-bus-hand-over) compares Hitachi pp. 201–206 and Sega's Dual CPU guide p. 1 with M6, F1–F2 and Y2. Cache reads can proceed and write-through stores need the bus. The master prioritises refresh then external requests over its own DMAC and CPU (official). Hitachi's direct example has two idle clocks each way. MiSTer favours the slave over a fresh SCU request (single-source). Mednafen charges slave accesses even without a switch. Neither settles the board delay.
- **How it could be settled** — Trace request, acknowledge and bus strobes with each owner pair, varying the phase of a simultaneous request. Separate precharge and refresh. Compare cached loops with cache-through accesses. See [U-4831](U-4831-saturn-scu-dma-duration.md) for DMA stalls.
- **Current implementation choice** — No extra hand-over charge. Outside locked TAS, earliest start wins. Ties prefer SCU DMA, a retaining DMAC, then master before slave with the local DMAC before its CPU. Cache hits need no grant (ADR-0056 §4, R-04 T2).
