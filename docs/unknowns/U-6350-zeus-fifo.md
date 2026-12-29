---
system: arcade
component: "Midway Zeus — Zeus 1 FIFO and INT2"
question: "How many words fit, what stalls a write and which event asserts and clears INT2?"
impact: high
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6350 — Zeus 1 FIFO and INT2

## Question

How many words fit, what stalls a write and which event asserts and clears
INT2?

## Why it matters

Busy polling and service of the next model can overlap rendering.

## What the references say

V 375–379,639–647,733–738 models a ready path and ties the interrupt to
enable. It does not expose a measured occupancy curve.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Submit mixed packet sizes behind a large primitive. Timestamp RDY, status,
last accepted word and both interrupt edges. Repeat with an incomplete packet
and a barrier.

## Current implementation choice

No Zeus driver yet. Keep occupancy, parser state, renderer progress and line
enable separate. Treat immediate readiness as comparison-only.
