---
system: arcade
component: "System 12 shared RAM"
question: "How are byte lanes and simultaneous PSX and H8 accesses resolved at the shared SRAM?"
impact: medium
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6012 — System 12 shared RAM

- **Question** — How are byte lanes and simultaneous PSX and H8 accesses resolved at the shared SRAM?
- **Why it matters** — A half-updated command can change the next input or audio report.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. S 203–206,1268–1301 exposes 16 KiB against a 64 KiB H8 view. The comparison shares halfwords without resolving electrical grant order.
- **How it could be settled** — Run byte walking patterns from both sides. Phase-sweep opposite writes and reads to the same word and to distinct words. Track waits and observed lane values.
- **Current implementation choice** — No driver yet. Start from corresponding halfwords in the common region. Record tie order explicitly as a model choice.
