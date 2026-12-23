---
system: a8
component: "Spin-up and power-on angle"
question: "How does the spindle start, stop and begin?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "Atari 8-bit SIO, disk drive and cassette specification (issue #1811) on 2026-12-22"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3325 — Spindle spin-up and rotational phase

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

**Question** — How long does each drive take to reach speed, how does the disk coast, and where is the index at power-on?

**Why it matters** — The first read after idle and the first phantom sector choice depend on it.

**What the references say** — References are numbered in the SIO specification. Altirra 4.40 turns the disk at full speed at once, adds 0.5 s before a mechanical operation from a stopped motor, keeps the angle while stopped and randomizes the initial angle (single-source, `disk.cpp:2816-2856`).

**How it could be settled** — Measure the index pulse of a real drive across motor start and stop.

**Current implementation choice** — Same as the reference, with the power-on angle taken from the session seed modulo one revolution.
