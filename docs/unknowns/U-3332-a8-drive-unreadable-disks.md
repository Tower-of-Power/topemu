---
system: a8
component: "SIO drives"
question: "How does a drive react to a disk its hardware cannot use, and which geometry bits does its status report?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "Atari 8-bit disk drive specification (issue #1825) on 2026-12-22"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3332 — A disk the drive cannot use

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

**Question** — What do an 810 and a 1050 return for a double-density, large-sector or two-sided disk, and an 810 for an enhanced-density one? Do status byte 0 bits 5-7 follow the drive or the disk?

**Why it matters** — Disk utilities probe a drive's density by reading and by asking for status.

**What the references say** — The drive specification says a copy of "another density" is skipped and lists the status bits, without saying which densities each drive decodes or what a single-density drive reports for a larger disk.

**How it could be settled** — Put enhanced, double-density and two-sided disks in a real 810 and 1050; record status and read results.

**Current implementation choice** — The 810 reads FM 128-byte copies; the 1050 reads FM and MFM 128-byte copies; both are single sided. The generic drive reads everything. A copy that cannot be read runs the not-found schedule. Status bits 5 and 6 come only from the generic drive, bit 7 from the 1050 and the generic drive, all from the inserted disk.
