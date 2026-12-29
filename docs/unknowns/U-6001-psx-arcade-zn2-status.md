---
system: arcade
component: "ZN-2 audio status"
question: "What event drives D3 of the halfword at 1FA60000 on COH-3002C?"
impact: high
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6001 — ZN-2 audio status

- **Question** — What event drives D3 of the halfword at 1FA60000 on COH-3002C?
- **Why it matters** — Polling software may wait for a clock crossing that register reads alone cannot produce.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. Z 180–187,250–260 links the vicinity to the CPU and SPU clock mismatch but changes a bit on reads without a timing source.
- **How it could be settled** — Read at different intervals with SPU disabled, then DMA4 active. Compare transitions to SPU sample and bus strobes. Check the neighbouring window separately.
- **Current implementation choice** — No driver yet. Do not implement the read toggle. Keep dependent boot claims open until an event source is identified.
