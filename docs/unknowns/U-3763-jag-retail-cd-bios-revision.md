---
system: jag
component: "CD BIOS revision"
question: "Which CD BIOS revision does the retail CD unit install at $3000, and does its jump table match the developer include file?"
impact: resolved
impact_note: "applies the developer documentation to retail titles"
filed_from: "[CD BIOS calls](../specs/jag/cd-bios-calls.md) (issue #770)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3763 — CD BIOS revision in retail units

- **Question** — Which CD BIOS revision does the retail CD unit install at $3000, and does its jump table match the developer include file?
- **Why it matters** — The documentation describes the developer revisions. Retail titles run the copy that the unit installs.
- **What the references say** — The manual says the BIOS is installed automatically in a retail unit and that developers had revisions 2.x and 4.x (`official`). It gives no retail revision. Titles built with the include file can only work if the table addresses match, which is a strong inference and not a statement.
  The [CD boot specification](../specs/jag/cd-boot.md) settles it: the retail CD ROM (SHA-1 `73883e7a6e9b132452436f7ab1aeaeb0776428e5`) carries revision 4.05, with `$0405` at `$3004`, and that copy equals Atari's published 4.05 file except for 4 bytes near its end. The jump table is the developer one (observed). Units with another CD ROM image are not known.
- **How it could be settled** — With a user-supplied retail CD boot ROM, stop at the entry of the boot code and read the version and the table.
- **Current implementation choice** — None yet. The trace design uses the developer addresses.
