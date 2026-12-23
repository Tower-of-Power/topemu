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
- **What the references say** — Not stated in what was read.
- **How it could be settled** — Research ticket R-DOCS.
- **Current implementation choice** — `ColourTable` stores 8 bits per component. 16-bit pixels bypass it.
