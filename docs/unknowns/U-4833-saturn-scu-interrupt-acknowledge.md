---
system: saturn
component: "SCU interrupt controller"
question: "When does an accepted interrupt leave the SCU status register, and how are equal-level sources ordered?"
impact: medium
impact_note: "interrupt handlers that poll the status register"
filed_from: "[SCU](../../crates/top-scu/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4833 — When an accepted SCU interrupt leaves the status register

- **Question** — Is the status bit of an accepted source cleared at the vector acknowledge cycle, when the level on the pins changes, or only by software? Between two pending sources of the same level (system manager and pad; the DMA end sources), which is presented first?
- **Why it matters** — A handler that reads the status register to find its source, or software that polls it with interrupts masked, sees a different value under each rule.
- **What the references say** — The SCU User's Manual gives the vector and level of each source and the mask and status registers. It does not state the moment of clearing or a tie rule (unknown). Mednafen (reading of its source): the bit is cleared when the level goes to the pins, and the request then stays there until the acknowledge cycle, also if software masks it. That cycle masks every source. The slave always gets 43h in the V-blank and 41h otherwise, also after the end of the H-blank.
- **How it could be settled** — The reference emulator's behaviour first; then a console program that raises two sources of equal level with interrupts masked, unmasks them and records the order of the handlers and the status register in each.
- **Current implementation choice** — The board clears the bit at the acknowledge cycle and masks every source there, like the reference. The slave's vectors are those of the reference. The pins of the master follow the status and mask registers: if software takes the request back before the cycle, the vector is what the data lines hold, where the reference still delivers it. At equal level the lower vector is presented first.
