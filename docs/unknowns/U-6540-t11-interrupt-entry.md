---
system: arcade
component: "DEC T-11"
question: "How many clocks does the T-11 take from the end of an instruction to the first fetch of a service routine, and does RTT take 11 microcycles or 8?"
impact: medium
impact_note: "Response time of every interrupt, race between processors"
filed_from: "[Atari System 2 research](../research/atari-system-2/README.md#3-main-processor)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6540 — DEC T-11

## Question

How many clocks does the T-11 take from the end of an instruction to the first fetch of a service
routine, and does RTT take 11 microcycles or 8?

## Why it matters

Response time of every interrupt, race between processors.

## What the references say

The user's guide gives a worst-case latency that includes the longest instruction (38 microcycles
and one clock) and the longest wait from `WAIT` (19 microcycles and one clock). It gives no time for
the entry alone. For `RTT` the user's guide has 33 clocks and one table of the engineering
specification has 8 microcycles, which is 24. MAME charges 114 clocks for an entry and 33 for `RTT`. See the [source keys](../research/atari-system-2/README.md#references).

## How it could be settled

Run a program on a T-11 that counts in a loop with an interrupt at a fixed rate. Or read the
microcode listing of the DC310.

## Current implementation choice

49 clocks for an entry: the published worst case minus the longest instruction. 33 clocks for `RTT`.
Both are constants of `top-t11`.
