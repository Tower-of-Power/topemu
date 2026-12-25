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
- **What the references say** — The SCU User's Manual (ST-097-R5) lists the registers and the start factors; the final specifications (ST-210) restrict them: no write to the A-bus, no read from VDP2, no access to low work RAM, read add 1 outside the A-bus input/output area, write add code 2 outside that area and the B-bus, at most two levels at once, and level 2 not during level 1. The crate header lists the items. They are rules for software, not the behaviour of a setup that breaks them (official for the rules, unknown for the violations).
- **How it could be settled** — The reference emulator's behaviour for the cases the documents leave open, then a console test that runs each combination and reads back the destination and the status register.
- **Current implementation choice** — Every setup is carried out. Outside the B-bus a write add code other than 0 adds 4, a count that is not a multiple of 4 ends with a short unit, unaligned reads keep the byte order, and nothing raises the DMA illegal interrupt. The header of `crates/top-scu/src/dma.rs` lists the choices.
