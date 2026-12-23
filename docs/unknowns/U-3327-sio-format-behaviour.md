---
system: a8
component: "Format timing and empty drive"
question: "How long is format and how does it fail?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "Atari 8-bit SIO, disk drive and cassette specification (issue #1811) on 2026-12-22"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3327 — Format duration and format without a disk

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

**Question** — How long does each drive take to format, what does it report with no disk, and can it list bad sectors?

**Why it matters** — Format tools show progress by time and check the returned list.

**What the references say** — References are numbered in the SIO specification. Altirra 4.40 models two passes per track (write and verify) on whole revolutions and returns an empty list (single-source, `disk.cpp:2438-2624`). The empty-drive case was not established.

**How it could be settled** — Format on real 810 and 1050 drives with a disk and empty, timing the Complete byte.

**Current implementation choice** — The duration of the header; with no disk, refuse as for a protected disk: `Error`, list `$FF $FF`, status `$BF`.
