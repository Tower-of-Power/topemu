---
system: jag
component: "CD BIOS data transfer"
question: "Which interrupt enables, GPU state and data fields does each CD BIOS init call set up, and which must the title set up?"
impact: high
impact_note: "the open CD BIOS cannot load data without it"
filed_from: "[Open CD BIOS](../../firmware/jag-open-cd/README.md) (issue #2338)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3898 — Contract between a title and the CD BIOS interrupt code

- **Question** — Which interrupt enables, GPU state and data fields does each CD BIOS init call set up, and which must the title set up?
- **Why it matters** — `CD_init`, `CD_initm` and `CD_initf` install GPU interrupt code that works beside the title's own GPU program. If both sides set an enable, or neither does, no data arrives or the title's interrupts are lost.
- **What the references say** — The [call list](../../crates/top-core/src/jag/cd_bios.rs) gives the size of the block, the registers it owns and the depth of the stack, and says that the title sets the stack in R31. The [Butch specification](../../crates/top-butch/src/lib.rs) says that the event arrives as GPU interrupt 1, vector `$F03010`. Neither says who writes that vector, the enable in `G_FLAGS`, Jerry's external interrupt enable or the enables in `BUTCH`, or when. Neither says how the end of the buffer or a read error stops the transfer. What lies behind the pointer at `$3074` is U-3877.
- **How it could be settled** — A research pass over the manual's sections on the three init calls and `CD_read`, then a log of the writes that a stock BIOS makes to those registers during each call.
- **Current implementation choice** — The open CD BIOS leaves the three init calls empty and refuses data reads.
