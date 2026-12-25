---
system: saturn
component: "SMPC NMI output"
question: "How long does the Saturn's SMPC hold the NMI line of the master processor low?"
impact: low
impact_note: "the level that a program reads in ICR.NMIL inside its NMI handler"
filed_from: "[machine](../../crates/top-machine-saturn/src/processor.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4852 — Length of the NMI pulse of the SMPC

- **Question** — After NMIREQ, the reset button or a clock change, for how long is the NMI line of the master SH-2 low?
- **Why it matters** — The interrupt comes from one edge, so its number does not depend on the length. A program can read the level of the pin in ICR.NMIL, and one that selects the rising edge takes the interrupt at the end of the pulse.
- **What the references say** — The SMPC User's Manual (ST-169-R1) says that the NMI is requested and gives no length. The SH7604 Hardware Manual (ADE-602-085C, table 15.5, p. 402) requires a pulse of at least three clocks (official, lower limit only). The reference emulator lowers and raises the line at the same instant (single source).
- **How it could be settled** — A console program that polls ICR.NMIL in its NMI handler against the free-running timer, or a logic analyser on the pin.
- **Current implementation choice** — Three system clocks, the lower limit (`NMI_LOW_CLOCKS`).
