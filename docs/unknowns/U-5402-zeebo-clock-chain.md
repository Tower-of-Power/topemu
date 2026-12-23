---
system: zeebo
component: "Clock tree"
question: "What is the exact clock chain of the chip: reference oscillator, PLL ratios for the 528 MHz processor clock and the nominal 133 MHz bus, and the steps of dynamic clock scaling?"
impact: low
impact_note: "only a low-level machine or a cycle model would need it"
filed_from: "[hardware research](../research/zeebo/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5402 — Clock tree: clock chain

- **Question** — What is the exact clock chain of the chip: reference oscillator, PLL ratios for the 528 MHz processor clock and the nominal 133 MHz bus, and the steps of dynamic clock scaling?
- **Why it matters** — Only a low-level machine or a cycle model would need it.
- **What the references say** — The developer guide prints 528 MHz and 133 MHz and mentions dynamic clock and voltage scaling. A 19.2 MHz reference is recalled for this chipset family.
- **How it could be settled** — Qualcomm's public chipset documentation, or a board-level measurement.
- **Current implementation choice** — The machine keeps one constant, 528 000 000 Hz, as the nominal instruction clock of the pacing model; nothing depends on the bus clock.
