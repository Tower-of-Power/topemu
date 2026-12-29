---
system: arcade
component: "NAOMI ELAN command processor"
question: "How deep is the queue and which events release waits, complete commands and signal texture DMA?"
impact: high
impact_note: "Geometry submission and command-stream deadlock"
filed_from: "[NAOMI hardware research](../research/naomi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5871 — NAOMI ELAN command processor

## Question

How deep is the queue and which events release waits, complete commands and
signal texture DMA?

## Why it matters

A command submitted too early can overwrite geometry. A wait released by the
wrong chip can leave the other renderer idle.

## What the references say

Each source is `single-source`. Letters and line numbers refer to the
[pinned references](../research/naomi/README.md#references).

[E 187–191,397–408,471–532] returns zero occupancy and uses fixed DMA latency.
[FE 111–119,1540–1581] reports one and can synthesize list interrupts.

## How it could be settled

Submit labelled empty records then increasing texture lengths and list waits.
Poll occupancy, both list banks, status and mask over time. Reset while full
and release each list separately. Compare the last accepted write with the
completion edge.

## Current implementation choice

No NAOMI driver exists at filing. Use a resumable queue and separate wait
causes. Constant occupancy and delay are comparison points only.
