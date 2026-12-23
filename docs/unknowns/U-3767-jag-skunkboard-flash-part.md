---
system: jag
component: "Skunkboard flash"
question: "Which flash chips do the Skunkboard revisions use, and how long do word programming and sector erase take?"
impact: low
impact_note: "progress and timeouts of flash uploads"
filed_from: "[Skunkboard](../../crates/top-cart/src/skunkboard.rs) (issue #797)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3767 — Skunkboard flash part and timing

- **Question** — Which flash chips do the Skunkboard revisions use, and how long do word programming and sector erase take?
- **Why it matters** — The firmware waits for status, so correctness does not depend on the time, but a program can use its own timeout.
- **What the references say** — The host firmware allows about 100 microseconds for each word (`official` for the use). The command set of revisions 2 and 3, the eight 8 KiB sectors at the bottom and the 63 sectors of 64 KiB per bank fit common 64 Mbit parts. No published file names the part.
- **How it could be settled** — Read the chip marking or its ID on each revision, then take the times from its data sheet.
- **Current implementation choice** — In `skunkboard`: 7 microseconds for a word and 0.4 seconds for a sector, figures typical of parts with this command set, held as two constants.
