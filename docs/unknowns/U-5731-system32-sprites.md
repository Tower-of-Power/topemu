---
system: arcade
component: "System 32 Sprite buffering"
question: "When are commands sampled and how do busy, overrun and end codes limit drawing?"
impact: high
impact_note: "A delayed buffer or premature end changes the visible frame and CPU status loops."
filed_from: "[System 32 research](../research/system32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5731 — System 32 Sprite buffering

## Question

When are commands sampled and how do busy, overrun and end codes limit drawing?

## Why it matters

A delayed buffer or premature end changes the visible frame and CPU status loops.

## What the references say

See the [source key](../research/system32/README.md#references).
Documented (single-source). [V 390–445] estimates status. [V2 4–14, 307–336, 1349–1385,
1498–1566, 1658–1729] uses a delayed update and a list bound. Neither measures throughput
or invalid table fetches.

## How it could be settled

Vary list length and total scaled area independently. Poll status while alternating manual
erase and exchange at known lines. Move markers through edge and interior pens and across
the end of RAM.

## Current implementation choice

No driver yet. Use the delayed reference event with two surfaces per screen. Bound accesses
and flag list exhaustion separately from any hardware overrun.
