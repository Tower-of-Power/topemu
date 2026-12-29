---
system: arcade
component: "System 12 DMA5 source and tail"
question: "When are program select and page captured for DMA5 and what happens past the final populated word?"
impact: high
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6011 — System 12 DMA5 source and tail

- **Question** — When are program select and page captured for DMA5 and what happens past the final populated word?
- **Why it matters** — The bootstrap can transfer across a program boundary or block awaiting completion.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. S 1303–1364,1520–1558 describes multiple selectors and truncates transfers. S 1652–1655 works around a wait. Neither establishes the actual tail.
- **How it could be settled** — Issue short transfers ending before, on and after a socket boundary. Vary select before start and between grants. Observe chip select, final RAM strobe, busy and DMA IRQ.
- **Current implementation choice** — No driver yet. Use the reported selectors on in-range transfers. Leave the tail unqualified, without forced completion or program patches.
