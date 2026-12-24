---
system: dc
component: "AICA sound processor"
question: "At what rate does the AICA clock its ARM7DI, and what instruction and memory timing does a sound driver observe?"
impact: medium
impact_note: "sound driver pacing and the interleave with the main processor"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5250 — AICA: the ARM clock and its timing

- **Question** — The divider from the 33.8688 MHz audio clock to the ARM clock, the cost of each bus cycle type on sound memory and on the register block, and the latency of the interrupt request.
- **Why it matters** — Sound drivers count loops for short delays, and the main processor waits on values the driver writes.
- **What the references say** — The chip documentation describes the registers. No document read states the processor clock. Flycast runs it at 22.5792 MHz, and MAME at 2.8224 MHz, one bus cycle in eight.
- **How it could be settled** — A probe driver that counts loop iterations between two timer interrupts on a console; the reference emulator's value as contract meanwhile.
- **Current implementation choice** — None. The plan (decision D10) puts the processor in the audio domain with the rate as a board parameter.
