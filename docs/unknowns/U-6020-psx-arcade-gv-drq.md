---
system: arcade
component: "GV SCSI DMA5"
question: "How far can DMA5 advance per NCR53CF96 request and when do terminal count and IRQ10 become visible?"
impact: high
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6020 — GV SCSI DMA5

- **Question** — How far can DMA5 advance per NCR53CF96 request and when do terminal count and IRQ10 become visible?
- **Why it matters** — A late byte can move the next phase into the data buffer or strand a transfer.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. V 463–517,585–605 drains bytes while requested at zero delay. F 1087–1127 establishes interrupt acknowledgement in the comparison.
- **How it could be settled** — Vary controller count versus DMA length by one byte around a word boundary. Capture DRQ pauses, FIFO level, RAM writes, IRQ10 and DMA completion, including reset mid-word.
- **Current implementation choice** — No driver yet. Use byte-granular service and a saved partial word. Treat immediate draining as a functional comparison only.
