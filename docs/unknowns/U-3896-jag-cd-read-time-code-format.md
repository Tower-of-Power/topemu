---
system: jag
component: "CD BIOS read call"
question: "Are the minutes, seconds and frames that CD_read takes in D0 binary or BCD, and does the table of contents use the same format?"
impact: low
impact_note: "decoded argument in the debugger"
filed_from: "[CD BIOS calls](../../crates/top-core/src/jag/cd_bios.rs) (issue #770)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3896 — Number format of CD BIOS time codes

- **Question** — Are the minutes, seconds and frames that CD_read takes in D0 binary or BCD, and does the table of contents use the same format?
- **Why it matters** — The debugger could print a wrong disc position if it assumed one format.
- **What the references say** — Our specification gives the byte positions of the three fields and no number format. The same holds for the fields of the table of contents.
- **How it could be settled** — A research pass over the documents the specification already cites, or a call with a position above 9 in one field on a title whose layout is known.
- **Current implementation choice** — The trace prints the three bytes in hexadecimal and converts nothing.
