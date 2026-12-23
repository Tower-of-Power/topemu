---
system: psx
component: "DMA"
question: "What do a zero block size in request mode and sync mode 3 do, and how does the hardware detect the end of a linked list?"
impact: low
impact_note: "malformed transfers and list termination"
filed_from: "[DMA specification](../../crates/top-psx/src/dma.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4585 — Undefined DMA encodings and the list end test

- **Question** — What do a zero block size in request mode and sync mode 3 do, and how does the hardware detect the end of a linked list? A zero word count means 65,536 words in burst mode; whether the same holds for the block size in request mode is not stated. Sync mode 3 is reserved. The list end marker is `0x00ff_ffff`, but the hardware may test only bit 23.
- **Why it matters** — A list that ends with another value having bit 23 set would stop or continue depending on the test.
- **What the references say** — `psx-spx` ("DMA Channels") gives the end marker and notes the doubt about the comparison. `doc (psx-spx)`.
- **How it could be settled** — Send lists ending in `0x0080_0000` and in `0x007f_ffff` and observe whether the transfer completes.
- **Current implementation choice** — `Channel::plan` treats a zero size or count as 65,536 and reports `Plan::Undefined` for mode 3. `list_ends` tests bit 23.
