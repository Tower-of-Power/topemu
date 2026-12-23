---
system: a8
component: "Drive receiver rate tolerance"
question: "Which bit rates does each drive decode?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "Atari 8-bit SIO, disk drive and cassette specification (issue #1811) on 2026-12-22"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3321 — Accepted bit rate of a drive receiver

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

**Question** — Over what range of bit cells does each drive decode a command or data frame, and does it check the stop bit?

**Why it matters** — Custom loaders and protections send at unusual POKEY divisors and expect silence or success.

**What the references say** — References are numbered in the SIO specification. Altirra 4.40 accepts command frames with a bit cell of 91..98 cycles and data frames within 5% of the expected cell (single-source, `siomanager.cpp:1222-1236`, `2207-2240`). The Hardware Reference Manual describes drive receivers as software loops that time from the start edge and do not check the stop bit.

**How it could be settled** — Sweep POKEY divisors against a real 810 and 1050 and record which frames are answered.

**Current implementation choice** — Each drive samples the line itself: falling edge, data bit `n` at `(n + 1.5) x Trx`, no stop bit check, `Trx` 94 at standard speed. The accepted range follows from the sampling.
