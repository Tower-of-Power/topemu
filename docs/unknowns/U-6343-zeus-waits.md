---
system: arcade
component: "Midway Zeus — C32 external bus timing"
question: "How do board wait controls, RAM arbitration and ready lines extend individual C32 strobes?"
impact: high
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6343 — C32 external bus timing

## Question

How do board wait controls, RAM arbitration and ready lines extend individual
C32 strobes?

## Why it matters

A missed wait changes the time of a command, gun read or interrupt even if
every data word matches.

## What the references say

T pp. 10-5–10-13,10-39 specifies base transfers. B 369–448,507–558,855–895
exposes configuration writes and a logical map without physical delays.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Alternate reads and writes to RAM, ROM and graphics, then overlap DMA. Log H1,
RDY, lanes and select duration before and after the normal configuration
sequence.

## Current implementation choice

No Zeus driver yet. Apply TI cycles and make each external beat stallable.
Keep board wait counts provisional.
