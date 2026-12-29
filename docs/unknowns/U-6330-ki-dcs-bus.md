---
system: arcade
component: "Killer Instinct DCS external bus and handshake"
question: "Which command bits and socket lines are driven, and how are overlapping host writes and DSP reads resolved?"
impact: high
filed_from: "[Killer Instinct hardware study](../research/killer-instinct/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6330 — DCS external bus and handshake

## Question

Which command bits and socket lines are driven, and how are overlapping host writes
and DSP reads resolved?

## Why it matters

Wrong ROM mirrors can corrupt DSP code. Incorrect ready timing can drop commands
during sound test.

## What the references say

K 221,475–495,611–621,766–775 and D 273–288,909–939,1503–1564 (single-source) give a
word latch, sparse image, shared RAM and auto-acknowledge. They do not establish
setup time, floating values or simultaneous priority.

See the [source key](../research/killer-instinct/README.md#references).

## How it could be settled

Probe latch strobes, IRQ2 and input-empty with walking bits and adjacent posts around
a DSP read. Check populated and upper half pages of every socket, wait control and
PM/DM aliases with synthetic patterns.

## Current implementation choice

No driver yet. Use the word latch, erased holes and auto-acknowledge as reference
contracts. Track command and consume edges separately, with deterministic tie order
for tests.
