---
system: dc
component: "GD-ROM drive"
question: "What are the complete replies of the request status, request mode and request error packets, including defaults and reserved bytes?"
impact: medium
impact_note: "the boot ROM and system calls read these blocks"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5262 — GD-ROM drive: status, mode and error reply blocks

- **Question** — Every byte of the 10-byte status block, the 32-byte mode block (speed, standby time, read flags, retry count, the drive and firmware identification strings) and the 10-byte error block, their power-on defaults, and which mode bytes can be written.
- **Why it matters** — The boot ROM reads the mode block's identification strings, and system calls return the status block to programs.
- **What the references say** — The packet specification names the fields; the defaults and the identification strings of retail drives are only in secondary sources.
- **How it could be settled** — Re-reading the specification (plan ticket R-05) and recording the blocks from a console.
- **Current implementation choice** — None yet.
