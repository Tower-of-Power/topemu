---
system: dc
component: "Holly system bus"
question: "What does sort DMA do with a malformed block, and what does SB_SDSTAW show on the way?"
impact: low
impact_note: "programs with a broken link table, or that read the table address back"
filed_from: "[DMA into the tile accelerator](../../crates/top-holly/src/ta_dma.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5235 — Sort DMA with malformed blocks

- **Question** — When does the chip decide that a block has no global parameter, and are the units before that point already in the tile accelerator? What happens when the size in the global parameter is below the smallest documented one, 4 units? In which steps does `SB_SDSTAW` advance, given that its low five bits are reserved?
- **What the references say** — Sega, *Dreamcast / Dev.Box System Architecture*, §2.6.5.3 (official): the command error interrupt comes when "the Global Parameters could not be found in the Sort-DMA transfer data"; sizes other than 4 to FF and 0 are not allowed; `SB_SDSTAW` "is incremented".
- **Current implementation choice** — A block fails at the first vertex or reserved parameter, or after 256 units of control parameters. Every unit goes to the tile accelerator. A size of 1 to 3 is taken as it is. `SB_SDSTAW` shows the address of the next start link, rounded down to 32 bytes.
- **How it could be settled** — A console test that runs sort DMA over such blocks and reads the registers and the tile lists back.
