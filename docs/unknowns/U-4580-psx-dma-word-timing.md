---
system: psx
component: "DMA"
question: "How many system clocks does one DMA word take on each channel?"
impact: medium
impact_note: "completion time of transfers and their interrupts"
filed_from: "[DMA specification](../../crates/top-psx/src/dma.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4580 — DMA clocks per word

- **Question** — How many system clocks does one DMA word take on each channel? The time per word differs per channel and device, and the CD-ROM channel is described with two different figures depending on the caller.
- **Why it matters** — Titles wait for DMA completion interrupts; streaming code is sensitive to when sector data becomes available.
- **What the references say** — `psx-spx` ("DMA Channels") lists clocks per word per channel, some marked as measured and some with a question mark. `doc (psx-spx)`, partial. The numbers were not copied here because this research did not re-read that table.
- **How it could be settled** — Time each channel's transfer of a known length against a timer on a console.
- **Current implementation choice** — The DMA module computes no timing. The machine crate will name the figures it uses and cite them.
