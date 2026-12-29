---
system: arcade
component: "FX-1B Zoom handshake"
question: "What deasserts the host busy indication at 1FBC0000 relative to sound IRQ and mailbox service?"
impact: medium
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6004 — FX-1B Zoom handshake

- **Question** — What deasserts the host busy indication at 1FBC0000 relative to sound IRQ and mailbox service?
- **Why it matters** — A second request may arrive before the first is accepted.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. Z 1046–1055 separates IRQ, status and shared bytes. T 139–149 pulses IRQ but returns constant status with tentative bit meaning.
- **How it could be settled** — Compare status before and after an IRQ, during DSP upload and with consecutive mailbox requests. Capture MN10200 interrupt and shared-memory selects.
- **Current implementation choice** — No driver yet. Represent interrupt and mailbox independently. Do not promote constant readiness to a hardware rule.
