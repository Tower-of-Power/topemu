---
system: a8
component: "NAK delay for bad read sector"
question: "When does the NAK for an invalid sector arrive?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "Atari 8-bit SIO, disk drive and cassette specification (issue #1811) on 2026-12-22"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3326 — NAK timing for a read with a bad sector number

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

**Question** — How long after the command frame does a drive NAK a read of sector 0 or past the last sector?

**Why it matters** — A loader that probes disk size measures only that it arrives within the OS timeout; cycle-exact code could tell.

**What the references say** — References are numbered in the SIO specification. Altirra 4.40 sends this NAK with no delay while it delays every other NAK (single-source, `disk.cpp:1640-1649`). Its comment says the 810 and 1050 both NAK these commands.

**How it could be settled** — Time the NAK on real drives.

**Current implementation choice** — Use the profile's normal NAK timing for every NAK.
