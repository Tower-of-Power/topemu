---
system: jag
component: "GameDrive GDBIOS files"
question: "Which negative values do the GDBIOS file functions return, how do they treat short reads and paths, and which layout do the date and time words have?"
impact: low
impact_note: "file functions of a TopEmu block"
filed_from: "[GameDrive](../../crates/top-cart/src/gamedrive.rs) (issue #797)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3775 — GameDrive file results and formats

- **Question** — Which negative values do the GDBIOS file functions return, how do they treat short reads and paths, and which layout do the date and time words have?
- **Why it matters** — A program can test for a specific error or show file dates.
- **What the references say** — The bindings only promise a negative value for a failure (`official`). The header describes the date word with time fields and the time word with date fields, which is probably a swapped comment, because the bit widths fit the FAT format with the names in the right order.
- **How it could be settled** — A test program on a real board that prints results for a missing file, the end of a file, a missing card and a file with a known date.
- **Current implementation choice** — None yet. Plan: -1 for every failure, and FAT date and time words.
