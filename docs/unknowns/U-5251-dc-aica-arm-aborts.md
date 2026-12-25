---
system: dc
component: "AICA sound processor"
question: "What does the ARM7DI inside the AICA do on an access outside its memory and registers, and does anything on the board raise a data abort?"
impact: low
impact_note: "defensive behaviour only"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5251 — AICA: aborts and out-of-range accesses of the ARM

- **Question** — Whether out-of-range addresses repeat sound memory, read a fixed value or abort, and whether the 26-bit address exception of the ARMv3 architecture can occur (the processor runs in 32-bit configuration).
- **Why it matters** — A crashed sound driver must fail as on hardware; the processor needs an answer for every address.
- **What the references say** — The ARM7DI data sheet describes the abort input; the chip documentation does not say what drives it. Sega, *Dreamcast / Dev.Box System Architecture*, §4.2.2.1 (official): the processor sees up to 8 MiB of sound memory from address 0, of which the console has 2 MiB, and the registers from `0080_0000`. Only the main processor can reach the clock.
- **How it could be settled** — A probe driver on a console.
- **Current implementation choice** — `top_arm::arm7di` sets the 32-bit configuration, which the data sheet recommends (§3.1.2), and writes the base register of an aborted transfer back (§3.4.3). In that configuration an address exception cannot occur. What the bus answers outside its ranges is still open.
