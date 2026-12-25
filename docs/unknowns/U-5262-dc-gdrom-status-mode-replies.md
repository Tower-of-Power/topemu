---
system: dc
component: "GD-ROM drive"
question: "Which texts does the drive identify itself with, and what does it answer where the packet specification is silent?"
impact: medium
impact_note: "the boot ROM and system calls read these blocks"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5262 — GD-ROM drive: identification and open replies

- **Question** — The identify device block. The drive information, system version and system date of the mode block of each drive revision. The control byte of an unused track entry. What the session packet says about a GD-ROM. The catalogue number and recording code replies when a disc has none. What an odd start offset does.
- **Why it matters** — The boot ROM reads the mode block, and programs can show or compare the texts.
- **What the references say** — Sega's packet specification (version 1.30) gives every field of the status, mode and error blocks and the defaults of the mode block. It gives the places of the texts and no values. Flycast quotes one set of texts of a retail drive (`SE`, `Rev 6.43`, `990408`); it was not checked on a console. The boot ROM wants "Rev" or "rev", a space and a digit in the version (observed, quirk 18 of the crate).
- **How it could be settled** — Recording the blocks from a console.
- **Current implementation choice** — The owner of the drive supplies the texts. The console uses the set that Flycast quotes, and a blank identify device block. Unused tracks have `FF`; the session packet follows the disc layout, so a GD-ROM has two sessions; the two codes are reported as not found; an odd offset is refused.
