---
system: a8
component: "ACK delay reference edge"
question: "Does the ACK delay end at the start or end of the byte?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "Atari 8-bit SIO, disk drive and cassette specification (issue #1811) on 2026-12-22"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3329 — Edge of the ACK byte that the ACK delay refers to

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

**Question** — Is the delay from COMMAND negation to ACK (588 us on the 810, 279 us on the 1050) measured to the start of the ACK byte or to its end?

**Why it matters** — The two readings differ by one byte time, 949 to 983 cycles, which moves every later phase of the command.

**What the references say** — References are numbered in the SIO specification. Altirra 4.40 describes the figure as running to the end of the ACK byte (`diskprofile.cpp`, comment above `mCyclesToACKSent`) but starts transmitting the byte when the delay expires (`disk.cpp:816-820`, `siomanager.cpp:1079-1082`). Single-source.

**How it could be settled** — Capture COMMAND and DATA IN on a real 810 and 1050.

**Current implementation choice** — The ACK start bit begins when the delay expires, as the reference behaves.
