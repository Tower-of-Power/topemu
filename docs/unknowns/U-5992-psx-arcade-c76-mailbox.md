---
system: arcade
component: "C76 interrupt and shared SRAM"
question: "What clocks C76 IRQ0 and IRQ2 and which SRAM locations alias across the two CPU views?"
impact: high
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5992 — C76 interrupt and shared SRAM

- **Question** — What clocks C76 IRQ0 and IRQ2 and which SRAM locations alias across the two CPU views?
- **Why it matters** — Input publication and sound service depend on the interrupt phase and ownership of the mailbox.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. N 122–127,625–628,671–683,732–764 gives two equal periodic sources and unequal views of the SRAM. The top 16 KiB of the PSX span has no clear counterpart.
- **How it could be settled** — Compare both interrupt pins to vertical sync over many fields. Drive opposing halfword patterns through spare SRAM locations and record address selects and coincident strobes.
- **Current implementation choice** — No driver yet. Use the two periodic requests for comparison and test the common 32 KiB first. Do not invent a mirror or inject reports.
