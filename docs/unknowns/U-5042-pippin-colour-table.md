---
system: pippin
component: "Pippin video"
question: "How wide are the colour table entries, and is the table also used as a gamma table in 16-bit mode?"
impact: low
impact_note: "exact colours"
filed_from: "[Pippin board specification](../../crates/top-pippin/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5042 — Colour table

- **Question** — How wide are the colour table entries, and is the table also used as a gamma table in 16-bit mode?
- **Why it matters** — Exact colours.
- **What the references say** — DingusPPC `82aa59be` keeps 8 bits per component, in the top three bytes of each word. In 16-bit mode it uses each 5-bit component as an index into the first 32 entries (`devices/video/taos.cpp:80-111`, `237-263`).
- **How it could be settled** — Research ticket R-DOCS.
- **Current implementation choice** — As the reference: `ColourTable` stores 8 bits per component and `direct15_to_rgb` takes each component from the table.
