---
system: jag
component: "CD BIOS jump table"
question: "How is the CD BIOS version at $3004 encoded, what do table slots $3060 to $306C hold in revision 2, and which test shows that the BIOS is resident?"
impact: medium
impact_note: "correct call names in the trace"
filed_from: "[CD BIOS calls](../specs/jag/cd-bios-calls.md) (issue #770)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3761 — CD BIOS version format and jump table residency

- **Question** — How is the CD BIOS version at $3004 encoded, what do table slots $3060 to $306C hold in revision 2, and which test shows that the BIOS is resident?
- **Why it matters** — A program can put its own code at $3000 before the BIOS is installed or on a machine that does not use it. The trace must not name such code as BIOS calls.
- **What the references say** — The developer include file gives the address of the version and no format (`official (vendor source)`). The manual says that `CD_initm` needs revision 3.0 and `CD_switch` revision 4.0, and nothing about their slots in older revisions (`official`). The example in the GameDrive maker's README loads that cartridge's service code at $3000 (`ref: RetroHQ/JagGD@8b00d9e219f926b55b8e8f09adebefe82c47e594:README.md:36`, `official`).
  Revision 4.05 holds the word `$0405` at `$3004` (observed, [CD boot specification](../specs/jag/cd-boot.md)), so the high byte is the major and the low byte the minor revision, in that revision at least.
- **How it could be settled** — Print the longword at $3004 and the 114 table bytes on a console with each revision. A user can do this with the debugger on their own BIOS.
- **Current implementation choice** — None yet. The trace design needs a fitted CD unit, shows the version word raw and marks a name as unverified until the retail layout is confirmed.
