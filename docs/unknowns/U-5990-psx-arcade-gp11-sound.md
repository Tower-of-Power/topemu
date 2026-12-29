---
system: arcade
component: "System 11 Sony audio"
question: "Does a COH-100 respond on the Sony SPU bus and is any output connected?"
impact: medium
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5990 — System 11 Sony audio

- **Question** — Does a COH-100 respond on the Sony SPU bus and is any output connected?
- **Why it matters** — A register probe could see an IRQ or a wait even on a C352-only audio route.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. N 206–254 labels a Sony part as an SPU on GP-11. N 742–799 only routes C352 and the GP-13 drawing differs.
- **How it could be settled** — Check package markings, memory traces and DAC continuity. Compare cold register reads, bus selects and IRQ9 against GP-13 using a diagnostic board.
- **Current implementation choice** — No driver yet. Model the documented Namco audio chain first. Leave Sony decode unqualified and allocate no speculative SPU RAM.
