---
system: arcade
component: "ROM8 and ROM8(64)"
question: "When does the upper page select change visible data and what drives an unpopulated ROM8 page?"
impact: medium
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5991 — ROM8 and ROM8(64)

- **Question** — When does the upper page select change visible data and what drives an unpopulated ROM8 page?
- **Why it matters** — Bank transitions can corrupt data at otherwise valid image offsets.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. N 540–558,632–661,712–728 models independent selectors and questions the extra write decode. Configured pages do not establish floating bus values.
- **How it could be settled** — Use a socket tester with distinct page patterns. Read all eight windows before and after each upper strobe, including a missing socket and halfword writes in either lane.
- **Current implementation choice** — No driver yet. Use the reported subsequent-write interpretation for populated pages. Separate absent pages from erased ROM.
