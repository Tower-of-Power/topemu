---
system: psx
component: "DMA interrupt register"
question: "What does a bus error do to the DMA channel that caused it?"
impact: medium
impact_note: "lists that end with an address outside RAM"
filed_from: "[DMA specification](../../crates/top-psx/src/dma.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4584 — DMA channel after a bus error

- **Question** — What does a bus error do to the DMA channel that caused it?
- **Why it matters** — Some programs end a command list with an address outside RAM on purpose. Whether the completion interrupt of the channel follows decides if they see the end.
- **What the references say** — `psx-spx` ("DMA Channels") says that an address outside RAM stops the transfer and sets bit 15 of the interrupt register, which forces the master flag. It does not say whether the start bit clears or whether the completion flag is set (`doc (psx-spx)`).
- **How it could be settled** — End a list at `0x0080_0000` with the completion interrupt enabled and read the control and interrupt registers.
- **Current implementation choice** — The start bit clears, bit 15 is set and the completion flag stays clear.
