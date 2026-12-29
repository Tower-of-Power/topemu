---
system: arcade
component: "ZN SIO0 routing"
question: "Which select combinations enable the input MCU and when can it drive DSR or return data?"
impact: high
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6000 — ZN SIO0 routing

- **Question** — Which select combinations enable the input MCU and when can it drive DSR or return data?
- **Why it matters** — The bus is shared with two CAT702 interfaces. A stale selection can stall startup or lose an input report.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. Z 129–149,270–289 describes the connections but questions the MCU select condition. I 43–140 models delayed DSR pulses.
- **How it could be settled** — Capture select, clock, DSR and line direction during normal DIP and motion polls. Deselect during each bit of an input byte. Record edge times only.
- **Current implementation choice** — No driver yet. Keep selection and input reporting as separate state machines. Use the timing in I for comparisons, with no fabricated security reply.
