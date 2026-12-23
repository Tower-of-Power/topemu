---
system: jag
component: "CD BIOS error flag"
question: "Which values of the CD BIOS error flag at $3E00 mean success and failure in each BIOS revision?"
impact: low
impact_note: "label of one debugger column"
filed_from: "[CD BIOS calls](../specs/jag/cd-bios-calls.md) (issue #770)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3760 — Meaning of the CD BIOS error flag by revision

- **Question** — Which values of the CD BIOS error flag at $3E00 mean success and failure in each BIOS revision?
- **Why it matters** — A trace that prints "error" for a successful call would mislead the person who debugs a title.
- **What the references say** — The manual of 15 June 1995 says 0 is success and any other value an error (`official`). The release notes of BIOS 4.05, dated August 1995, say that the sense of the flag changed in that release and give no values (`official (vendor source)`). They do not say whether 4.05 adopted the documented sense or left it.
- **How it could be settled** — Read the flag after one successful and one failed acknowledged call, on revisions 2.x, 4.04 and 4.05 and on a retail unit.
- **Current implementation choice** — None yet. The trace design shows the raw value without a success or failure label.
