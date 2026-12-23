---
system: psx
component: "DMA interrupt register"
question: "What do bits 6..0 and bit 15 of the DMA interrupt register do?"
impact: medium
impact_note: "interrupt timing of block and linked-list transfers"
filed_from: "[DMA specification](../../crates/top-psx/src/dma.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4584 — Low bits of the DMA interrupt register

- **Question** — What do bits 6..0 and bit 15 of the DMA interrupt register do? Two descriptions exist: low bits as plain storage with bit 15 forcing an interrupt, or low bits selecting an interrupt per block with bit 15 as a bus error flag.
- **Why it matters** — If the per-block reading is right, a transfer by blocks raises several interrupts instead of one.
- **What the references say** — Both descriptions come from revisions of `psx-spx` ("DMA Channels"). `doc (psx-spx)`, conflicting.
- **How it could be settled** — Run a transfer by blocks with each low bit set and count the interrupts; write bit 15 and read the master flag.
- **Current implementation choice** — The bits are stored and read back. Bit 15 forces the master flag, which both descriptions agree on. `block_interrupts` exposes the low bit so the machine can act on it once settled.
