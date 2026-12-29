---
system: arcade
component: "NAOMI Dual CLX2 bus"
question: "How are channel 2, ELAN and host broadcasts ordered when only one CLX2 can accept a transfer?"
impact: high
impact_note: "Duplicated packets, lost bursts and interrupt ordering"
filed_from: "[NAOMI hardware research](../research/naomi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5870 — NAOMI Dual CLX2 bus

## Question

How are channel 2, ELAN and host broadcasts ordered when only one CLX2 can
accept a transfer?

## Why it matters

Retrying an entire broadcast can duplicate the packet on A. Releasing it early
can leave B without a list terminator.

## What the references say

Each source is `single-source`. Letters and line numbers refer to the
[pinned references](../research/naomi/README.md#references).

[N 1346–1420,1463–1517] models two interrupt banks and dual writes but leaves
B transfers incomplete. [E 477–544] models distribution without independent
backpressure.

## How it could be settled

Fill B while leaving A idle. Alternate targeted and broadcast packets with
distinct tags alongside a channel 2 transfer. Compare list positions, both
interrupt banks, memory signatures and release order, then exchange A and B.

## Current implementation choice

No NAOMI driver exists at filing. Track acceptance separately and preserve
both masks. Merge eligible interrupt levels only at the CPU pins.
