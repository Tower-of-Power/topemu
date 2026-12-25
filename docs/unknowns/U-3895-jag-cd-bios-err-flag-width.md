---
system: jag
component: "CD BIOS error flag"
question: "Is the CD BIOS error flag at $3E00 a byte, a word or a longword?"
impact: resolved
impact_note: "width of one debugger column"
filed_from: "[CD BIOS calls](../../crates/top-core/src/jag/cd_bios.rs) (issue #770)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3895 — Width of the CD BIOS error flag

- **Question** — Is the CD BIOS error flag at $3E00 a byte, a word or a longword?
- **Why it matters** — A trace that shows neighbouring data as part of the flag could look like an error value.
- **What the references say** — A word. The installed code of revisions 2.0 and 4.05 writes it with word stores (`official (vendor source)`, see the [module](../../crates/top-core/src/jag/cd_bios.rs)).
- **How it could be settled** — Settled by the installed code.
- **Current implementation choice** — The trace shows the longword at $3E00. The flag is its high word. The open CD BIOS writes a word.
