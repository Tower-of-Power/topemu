---
system: dc
component: "GD-ROM drive"
question: "Which identities, GD session and lead-out fields, invalid code bytes and odd-offset responses does a real drive return?"
impact: medium
impact_note: "the boot ROM and system calls read these blocks"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5262 — GD-ROM drive: identification and open replies

- **Question** — Which identify and mode values belong to each drive revision? How many sessions does a GD report, and which control nibble appears on the low-density lead-out? What fills invalid catalogue and recording codes? How does the drive reject an odd start offset?
- **Why it matters** — The ROM checks the version string. Disc software can distinguish sessions and inspect invalid fields.
- **Resolved** — Sega SPI pp. 25–26 and 42–58 define the identification, status, mode, error and session layouts. Pages 74–75 require validity bit 7 of byte 8 clear for missing codes. Offsets must be even (`official`). An unused TOC slot including its control byte is all ones (`consensus`, [drive specification, quirks 10, 18 and 19 and references 4–8](../../crates/top-gdrom/src/lib.rs)).
- **What the references say** — Flycast reports mode version `Rev 6.43` dated `990408` and two GD sessions. MAME uses `Rev 6.42` dated `990316` and one session. WashingtonDC also returns one for GDI and CHD. The disagreement leaves Flycast as the `single-source` contract. Its GDI layout gives the low-area lead-out data control even after an audio track. Its missing catalogue number contains ASCII zero digits. No console measurement establishes the invalid bytes or revision mapping.
- **How it could be settled** — Compare identification and mode on named drives. Read both TOCs and sessions 0, 1 and 2 on the same GD. Request missing codes and record the sense response immediately after an odd offset.
- **Current implementation choice** — The console uses Flycast's mode texts and a blank identify block. Session count follows the disc layout. The last track supplies lead-out control for each area. Missing codes have zero-filled text and clear validity. Odd offsets give `5/26/00`.
