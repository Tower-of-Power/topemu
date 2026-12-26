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
- **What the references say** — [R-04 clock comparison](../research/dc/aica.md#arm-clock-and-address-decode) pins the sources. Sega §4.2.2 gives the audio block 512 cycles per stereo frame (`official`). Use that budget for the ARM as in Flycast (`single-source`). MAME budgets 64. Neither establishes the actual bus grant rate.
- **How it could be settled** — Measure iterations between timer A interrupts on a console. Compare an unrolled arithmetic loop with sequential RAM loads, branches and register reads. Vary DSP and slot traffic to separate instruction cost from contention. Measure entry latency separately.
- **Current implementation choice** — [Board sound](../../crates/top-dc/src/sound.rs) runs the ARM before synthesis, charging one clock per bus cycle and carrying excess clocks into the next frame. The 512-cycle budget agrees with the reference. The flat bus cost remains provisional.
