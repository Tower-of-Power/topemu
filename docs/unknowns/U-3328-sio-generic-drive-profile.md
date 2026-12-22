---
system: a8
component: "Generic double density drive"
question: "Which hardware does the generic profile stand for?"
impact: low
filed_from: "[Atari 8-bit SIO, disk drive and cassette specification](../../crates/top-sio/src/lib.rs) (issue #1811) on 2026-12-22"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3328 — Identity of the generic double density drive

**Question** — Which real drive, if any, should the generic double density profile match?

**Why it matters** — Its command set and timing mix 810 delays with XF551-style high speed and Percom commands, so no hardware test can confirm it.

**What the references say** — References are numbered in the [SIO specification](../../crates/top-sio/src/lib.rs). Altirra 4.40 has a synthetic Generic profile (single-source, `diskprofile.cpp:135-311`).

**How it could be settled** — Replace it with a measured profile if a title needs a specific double density drive.

**Current implementation choice** — Keep the reference's Generic columns.
