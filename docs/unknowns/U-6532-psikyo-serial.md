---
system: arcade
component: "Psikyo 93C56 serial organization"
question: "Which serial part, sequential-read mode, write timing and factory byte order does each board use?"
impact: medium
filed_from: "[Psikyo SH-2 research](../research/psikyo-sh2/README.md) (issue #5275)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6532 — Psikyo 93C56 serial organization

## Question

Which serial part, sequential-read mode, write timing and factory byte order does each
board use?

## Why it matters

Word-oriented or shortened commands can read plausible but wrong settings and fail after a
power cycle.

## What the references say

Single-source. S:858,1234–1235,1310–1311,1341–1343 and D:107,536 use byte organization but
factory loading differs. EE:388–427,1082–1121 distinguishes nine shifted bits from 256
cells and allows streaming as an option. F:625–636 gives an extra bit for ordinary
commands.

[Source keys and pinned revisions](../research/psikyo-sh2/README.md#references). The hardware answer is unknown.

## How it could be settled

Identify organization straps. Clock a known pattern across the last cell, then time dummy,
busy and ready transitions for each enabled edit. Compare serial read hashes with raw and
pair-swapped seeds.

## Current implementation choice

`crates/top-eeprom-93c46` models the ×8 Microchip 93C56: nine address clocks, eight of them
index a byte, and sequential reads go on past the last cell. The board uses the
longest times of that part (`crates/top-arcade-psikyo-sh2/src/board.rs`). Apply any file
normalization once.
