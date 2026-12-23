---
system: a8
component: "SIO drives"
question: "When does a drive answer a refused format or an empty-drive read, and what follows a disk change during a command?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "Atari 8-bit disk drive specification (issue #1825) on 2026-12-22"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3334 — Slot times the drive quirks do not give

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

**Question** — At what time does the `E` of a refused format leave the drive? Does an empty 810 start its motor for a read? What does a read or format report when the disk is changed while it runs?

**Why it matters** — Only programs that time errors or swap disks during an operation.

**What the references say** — Quirks 15, 32 and 34 give the results and the write case, not these times.

**How it could be settled** — Time the bytes on a real 810 and 1050, and open the door during an operation.

**Current implementation choice** — A refused format and an invalid PERCOM block send `E` when the slot before them ends (the command ACK or the data ACK). The empty 810 spins up before its two revolutions. A read in progress searches the disk that is in the drive at each attempt, and a format whose disk changed ends with `E` and status `$EF`.
