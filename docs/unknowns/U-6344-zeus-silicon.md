---
system: arcade
component: "Midway Zeus — C32 silicon revision"
question: "Which C32 revisions are populated and which extended parallel operands are available?"
impact: medium
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6344 — C32 silicon revision

## Question

Which C32 revisions are populated and which extended parallel operands are
available?

## Why it matters

A later legal instruction can be undefined on an earlier DSP.

## What the references say

T pp. 13-8–13-9,13-26 dates extended operands to revision 2.0. B
1413–1417,1463–1467 gives the part and clock without a stepping.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Inventory package markings against dated board revisions. On identified
silicon compare legal register and memory alternatives with distinct operand
sentinels.

## Current implementation choice

No Zeus driver yet. Separate revision capability from decode. Avoid inventing
an illegal-instruction trap.
