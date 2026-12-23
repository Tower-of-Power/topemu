---
system: jag
component: "Skunkboard EEPROM"
question: "Which Skunkboard revisions have a serial EEPROM, of which size, and how do the two USB controller pins of revision 5 select one of the two?"
impact: low
impact_note: "saves of programs that run from a Skunkboard"
filed_from: "[Skunkboard](../specs/jag/skunkboard.md) (issue #797)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3768 — Skunkboard save EEPROM by revision

- **Question** — Which Skunkboard revisions have a serial EEPROM, of which size, and how do the two USB controller pins of revision 5 select one of the two?
- **Why it matters** — A program that saves must find the same memory as on the board the user selected.
- **What the references say** — Published notes for revision 5 describe two positions for 93C46, 93C66 or 93C86 parts and a gate that combines the console select with GPIO25 and GPIO28, and mention that revision 4 already had EEPROM support (`official`). Nothing covers the pin state after reset, or revisions 1 to 3.
- **How it could be settled** — The revision 4 and 5 schematics, or a detection program on a board.
- **Current implementation choice** — None yet. Plan: no EEPROM on revisions 1 to 3, and revisions 4 and 5 left out of the first version.
