---
system: arcade
component: "Midway Zeus — C32 DMA priority and terminal count"
question: "Which priority encodings rotate grants, and does a halted zero count start with TC set?"
impact: high
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6341 — C32 DMA priority and terminal count

## Question

Which priority encodings rotate grants, and does a halted zero count start
with TC set?

## Why it matters

Both alter cycle ownership and whether a peripheral ever sees its last word.

## What the references say

T table 12-6 assigns rotation to PRI 10 and channel 0 bit 14 set. Sections
12.3.5–6 and table 12-8 say 01 and bit 14 clear. Page 12-54 conditions startup
on count or TC, while p. 12-58 describes a zero count wrapping through 2²⁴
transfers.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Compare tagged reads from both channels and the CPU on one port for each
setting. Insert an idle cycle, repeat on separate ports, then arm counts 0 and
1 with TC clear and set and observe the first request and DINT.

## Current implementation choice

No Zeus driver yet. Use the detailed arbitration sections for comparison.
Separate startup from decrement and flag disputed combinations.
