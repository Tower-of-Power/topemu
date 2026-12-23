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
- **Why it matters** — A crashed sound driver must fail as on hardware; `top-arm` has no fault path yet.
- **What the references say** — The ARM7DI data sheet describes the abort input; the chip documentation does not say what drives it.
- **How it could be settled** — A probe driver on a console.
- **Current implementation choice** — None yet.
