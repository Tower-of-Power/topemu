---
system: dc
component: "GD-ROM drive"
question: "For expected type 3, which bytes follow the Mode 2 user data in the 2336-byte transfer?"
impact: low
impact_note: "programs comparing the tail of a Mode 2 sector"
filed_from: "[GD-ROM sector selection](../../crates/top-gdrom/src/sector.rs) (#2880)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5265 — GD-ROM Mode 2 padding

- **Question** — Does a type 3 read return the recorded trailer or padding made by the drive?
- **Why it matters** — Software can inspect the bytes after the payload even if the transfer size is correct.
- **What the references say** — Sega SPI pp. 66–67 (`official`) include the eight-byte subheader in 2336 bytes. Form 2 leaves four bytes after 2324. Form 1 leaves 280 after 2048, although the text says 28. Flycast selects 2340 bytes when header, subheader and data are all selected (`single-source`, [drive references 4 and 8](../../crates/top-gdrom/src/lib.rs)). The length alone cannot establish the tail contents.
- **How it could be settled** — Read known Form 1 and Form 2 sectors on a console with expected type 3 and compare the reported lengths and tails with full-sector reads of the same frames.
- **Current implementation choice** — Use 2336 bytes starting at the subheader for the data selection, keeping the recorded trailer.
