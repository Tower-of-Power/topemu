---
system: arcade
component: "System 12 reset ordering"
question: "Which transaction first establishes the twelve bytes checked at RAM 00010000 on some System 12 boards?"
impact: high
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6010 — System 12 reset ordering

- **Question** — Which transaction first establishes the twelve bytes checked at RAM 00010000 on some System 12 boards?
- **Why it matters** — A preload can hide a missing reset or DMA event and give a false boot result.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. S 1132–1139,1250–1259 seeds RAM in one configuration without a confirmed writer. S 1118–1130 uses the same processor without that step.
- **How it could be settled** — Compare cold and warm reset bus timelines. Trigger on the first write or DMA grant to that range, recording address, master and timing only.
- **Current implementation choice** — No driver yet. Run from reset without a preload. Isolate any dependent configuration until a normal producer is observed.
