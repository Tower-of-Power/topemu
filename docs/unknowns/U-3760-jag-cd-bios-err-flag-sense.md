---
system: jag
component: "CD BIOS error flag"
question: "Which values of the CD BIOS error flag at $3E00 mean success and failure in each BIOS revision?"
impact: low
impact_note: "label of one debugger column"
filed_from: "[CD BIOS calls](../../crates/top-core/src/jag/cd_bios.rs) (issue #770)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3760 — Meaning of the CD BIOS error flag by revision

- **Question** — Which values of the CD BIOS error flag at $3E00 mean success and failure in each BIOS revision?
- **Why it matters** — A trace that prints "error" for a successful call would mislead the person who debugs a title.
- **What the references say** — The manual of 15 June 1995 says 0 is success and any other value an error (`official`). The installed code of revision 2.0 does that. The installed code of revision 4.05 writes 0 for an error reply and 1 for any other, which is the change its release notes mention (`official (vendor source)`, see the module). Which sense the revisions in between use was not checked.
- **How it could be settled** — Read the routine behind the acknowledge call in a 2.x or 4.0x image between those two.
- **Current implementation choice** — The trace keeps the raw value without a success or failure label. The [open CD BIOS](../../firmware/jag-open-cd/README.md) follows 4.05, the revision it reports.
