---
system: dc
component: "GD-ROM drive"
question: "How does the drive divide a PIO reply into blocks and update Byte Count between words?"
impact: medium
impact_note: "PIO interrupt count and the last word of a short transfer"
filed_from: "[GD-ROM drive](../../crates/top-gdrom/src/lib.rs) (#2880)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5264 — GD-ROM PIO block size

- **Question** — Can a block cross a sector? How does the drive treat zero or odd host Byte Count limits, and does the announced count decrease during the block?
- **Why it matters** — The host reads a word at a time and may service one interrupt per block.
- **What the references say** — Sega SPI pp. 8, 13–14 and 31–36 (`official`) specify a 16-bit port and an announced byte count stable at least until a word moves. A zero packet allocation transfers nothing. This leaves a zero task-file limit open. Flycast batches sectors and decrements the count on reads. WashingtonDC limits blocks to 32 KiB and tracks consumption separately (each `single-source`, [drive references 4, 7 and 8](../../crates/top-gdrom/src/lib.rs)).
- **How it could be settled** — On a console request two adjacent sectors with limits 0, 1, 511, 512, 2048 and 4096. Record reason and count at each interrupt and after the first and last words. Repeat with a short odd status allocation.
- **Current implementation choice** — Round the host limit down to even and treat a resulting zero as unlimited. Hold the announced count, split at sector boundaries, zero an unused input high byte and ignore an unused output high byte.
