---
system: psx
component: "DMA"
question: "What does a DMA channel do in sync mode 3, and what does bit 8 do in linked-list mode?"
impact: low
impact_note: "encodings no known program uses"
filed_from: "[DMA specification](../../crates/top-psx/src/dma.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4585 — Undefined DMA encodings

- **Question** — What does a DMA channel do in sync mode 3, and what does bit 8 do in linked-list mode?
- **Why it matters** — No known program uses either; hardware tests may.
- **What the references say** — `psx-spx` ("DMA Channels") calls mode 3 reserved and gives bit 8 in linked-list mode as a question: "transfer header before data?" (`doc (psx-spx)`).
- **How it could be settled** — Start a channel with each encoding and read back its registers and the data that arrived.
- **Current implementation choice** — Sync mode 3 never completes. Bit 8 is ignored for linked lists.
