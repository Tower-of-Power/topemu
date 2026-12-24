---
system: saturn
component: "CPU bus arbitration"
question: "What does a hand-over of the Saturn CPU bus cost between the master SH-2, the slave SH-2 and the SCU DMA, and who wins a tie?"
impact: high
impact_note: "relative speed of the two processors; DMA timing against blanking"
filed_from: "[board](../../crates/top-saturn/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4803 — Cost of a CPU bus hand-over

- **Question** — How many system clocks pass between one owner's last cycle and the next owner's first, for each pair of owners? Does a processor running from its cache continue while the other owns the bus? When both processors request at once, which is granted, and how long may one hold the bus? How long is a processor stalled by an SCU DMA of a given length?
- **Why it matters** — Software polls shared memory from both processors and times work against the blanking interrupts. The relative progress of the two processors is visible to it.
- **What the references say** — The SH7604 Hardware Manual describes the bus request and grant signals and their timing in the bus controller chapter (official for the chip). The Saturn documents describe the two processors sharing the bus and do not give the board's arbitration timing (unknown).
- **How it could be settled** — The reference emulator's model (research ticket R-04); a console program in which each processor counts loops while the other runs a known access pattern, compared against the free-running timers.
- **Current implementation choice** — A hand-over costs nothing. The owner whose access would start first is served, and on a tie the order is SCU DMA, a DMA controller that keeps the bus, master, slave. A processor that runs from its cache goes on while another owns the bus. ADR-0056 §4 and `top_machine_saturn::machine` have the rule.
