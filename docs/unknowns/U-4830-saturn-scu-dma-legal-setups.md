---
system: saturn
component: "SCU DMA"
question: "Which SCU DMA source, destination, add value and mode combinations are legal on each bus, and what does an illegal setup do?"
impact: high
impact_note: "transfers to the video and sound chips at boot and every frame"
filed_from: "[SCU](../../crates/top-scu/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4830 — Legal SCU DMA setups and the result of illegal ones

- **Question** — Which combinations of source area, destination area, read add, write add and direct or indirect mode does each DMA level accept, and what happens for the others: no transfer, a partial transfer, the DMA illegal interrupt, or a hang?
- **Why it matters** — Software moves data to the video and sound chips with these transfers. A wrong add value on the B-bus shifts or drops data.
- **What the references say** — The SCU User's Manual lists the registers and the start factors and restricts some combinations; a later technical bulletin corrects the list. The restrictions are stated as rules for software, not as the behaviour of a setup that breaks them (official for the rules, unknown for the violations).
- **How it could be settled** — A research pass over the manual and the bulletin with the pages open, then the reference emulator's behaviour for the cases the documents leave open, then a console test that runs each combination and reads back the destination and the status register.
- **Current implementation choice** — The crate stores the registers and reports a start to the board. It moves no data yet (plan ticket SCU-05).
