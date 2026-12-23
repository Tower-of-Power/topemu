---
system: jag
component: "CD BIOS revision"
question: "Which CD BIOS revision does the retail CD unit install at $3000, and does its jump table match the developer include file?"
impact: medium
impact_note: "applies the developer documentation to retail titles"
filed_from: "[CD BIOS calls](../specs/jag/cd-bios-calls.md) (issue #770)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3763 — CD BIOS revision in retail units

- **Question** — Which CD BIOS revision does the retail CD unit install at $3000, and does its jump table match the developer include file?
- **Why it matters** — The documentation describes the developer revisions. Retail titles run the copy that the unit installs.
- **What the references say** — The manual says the BIOS is installed automatically in a retail unit and that developers had revisions 2.x and 4.x (`official`). It gives no retail revision. Titles built with the include file can only work if the table addresses match, which is a strong inference and not a statement.
- **How it could be settled** — With a user-supplied retail CD boot ROM, stop at the entry of the boot code and read the version and the table.
- **Current implementation choice** — None yet. The trace design uses the developer addresses.
