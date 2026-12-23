---
system: jag
component: "Skunkboard USB controller port"
question: "Does the EZ-HOST port use one auto-advancing address for reads and writes, does it buffer a word ahead on reads, and what does an address above the 16 KiB RAM return?"
impact: low
impact_note: "programs that mix reads and writes without setting the address"
filed_from: "[Skunkboard](../../crates/top-cart/src/skunkboard.rs) (issue #797)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3766 — Skunkboard HPI address pointer

- **Question** — Does the EZ-HOST port use one auto-advancing address for reads and writes, does it buffer a word ahead on reads, and what does an address above the 16 KiB RAM return?
- **Why it matters** — The board firmware always sets the address before it changes direction, so it does not show the answer.
- **What the references say** — Firmware and library copy blocks with one address write and consecutive accesses (`official` for the use). A disabled line in the firmware notes that one address write broke the address register, without an explanation.
- **How it could be settled** — The Cypress CY7C67300 data sheet, HPI chapter, then a check on a board.
- **Current implementation choice** — In `skunkboard`: one pointer that advances by a word after each access in either direction, with no read buffer. Addresses above the RAM read `$FFFF`.
