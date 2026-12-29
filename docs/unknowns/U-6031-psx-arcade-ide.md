---
system: arcade
component: "System 573 IDE timing"
question: "What are the bus waits and status transitions at the final PIO halfword of a manual DMA5 burst?"
impact: high
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6031 — System 573 IDE timing

- **Question** — What are the bus waits and status transitions at the final PIO halfword of a manual DMA5 burst?
- **Why it matters** — An extra read can consume the following packet or corrupt installation data.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. K 470–504 specifies manual DMA over PIO. D 391,1151–1203 substitutes delayed batches and extends some transfers.
- **How it could be settled** — Read authored sectors with DMA lengths around the requested packet length. Correlate IORD, DRQ, status versus alternate status, IRQ10 and DMA IRQ. Repeat with a short final phase.
- **Current implementation choice** — No driver yet. Use counted PIO cycles, preserve residual data and never synthesize extra reads.
