---
system: jag
component: "CD BIOS error flag"
question: "Is the CD BIOS error flag at $3E00 a byte, a word or a longword?"
impact: low
impact_note: "width of one debugger column"
filed_from: "[CD BIOS calls](../../crates/top-core/src/jag/cd_bios.rs) (issue #770)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3895 — Width of the CD BIOS error flag

- **Question** — Is the CD BIOS error flag at $3E00 a byte, a word or a longword?
- **Why it matters** — A trace that shows neighbouring data as part of the flag could look like an error value.
- **What the references say** — Our specification gives the address and says that both developer revisions have data at $3E00 to $3E07. It does not give the width.
- **How it could be settled** — A research pass over the documents the specification already cites.
- **Current implementation choice** — The trace shows the longword at $3E00 as one raw value.
