---
system: a8
component: "Drive status bits 0 and 1"
question: "Do disk drives report frame errors in status?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "Atari 8-bit SIO, disk drive and cassette specification (issue #1811) on 2026-12-22"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3322 — Command and data frame error bits of drive status

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

**Question** — When do real disk drives set bits 0 and 1 of the first status byte, and when do they clear them?

**Why it matters** — Software that reads status after a deliberate bad frame sees a different byte.

**What the references say** — References are numbered in the SIO specification. The Hardware Reference Manual says bit 0 is generally set on a command frame error and bit 1 on a data frame error, both cleared by a successful command (p. 225-226). Atari800 documents the bits in a comment and never sets them. Altirra 4.40 never sets them for disk drives.

**How it could be settled** — On a real 810 and 1050, send a bad checksum, an unsupported command and a bad data frame, then read status after each.

**Current implementation choice** — Both bits are always 0, as in the reference.
