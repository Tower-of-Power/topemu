---
system: a8
component: "Controller status byte per condition"
question: "Which status values are right where manual and reference differ?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "Atari 8-bit SIO, disk drive and cassette specification (issue #1811) on 2026-12-22"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3323 — Controller status values where sources differ

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

**Question** — Which value does each drive report at power-on, after a disk change, with no disk and for each sector error?

**Why it matters** — Copy protections compare the status byte after a read of a damaged sector.

**What the references say** — References are numbered in the SIO specification. Altirra 4.40 derives the values in the header (single-source). The Hardware Reference Manual's tables (p. 294-297) list values for some 1050 cases, among them address field errors and no disk, that differ from what the emulator returns.

**How it could be settled** — Read status on real drives with disks holding each kind of damage, and with the drive empty.

**Current implementation choice** — Follow Altirra: the values in the header.
