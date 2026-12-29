---
system: arcade
component: "Midway Zeus — PIC and I/O ASIC handshake"
question: "What are the reset enable state, strobe sampling, ready lifetime and interrupt routing of each fitted I/O ASIC and PIC?"
impact: high
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6362 — PIC and I/O ASIC handshake

## Question

What are the reset enable state, strobe sampling, ready lifetime and interrupt
routing of each fitted I/O ASIC and PIC?

## Why it matters

PIC and clock diagnostics can time out even with a correct nibble stream.

## What the references say

M pp. 18,41 identifies PIC diagnostics and U76. B
1437–1461,1490–1530,1548–1551 varies enable defaults. J
418–499,735–822,1016–1029,1092–1094,1147–1155 models readiness using time and
read count.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Measure only edge timing, direction, status and interrupt changes during
operator diagnostics. Vary read spacing independently of count. Identify the
part clock and reset pins per revision.

## Current implementation choice

No Zeus driver yet. Keep protocol phases explicit. Require a verified PIC path
for exact qualification. No generated identities or stored responses.
