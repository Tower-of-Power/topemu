---
system: arcade
component: "Model 1 TGP shared RAM"
question: "How do the four RAM ports stride, alias and arbitrate against the V60?"
impact: high
filed_from: "[Sega Model 1 hardware research](../research/model1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5772 — TGP shared RAM

## Question

How do the four RAM ports stride, alias and arbitrate against the V60?

## Why it matters

Simultaneous attacks in Virtua Fighter depend on collision data sharing.

## What the references say

**Documented**, `single-source` [references](../research/model1/README.md#references).
[T 62–98, 152–179] uses stride four for bit 18. [T0 157–173] instead selects the upper
half. [D 10–13] reports collision problems without isolating the cause.

## How it could be settled

Fill each component of four-word tuples with independent counters. Walk all four ports
across 0FFF and 1FFF, varying bit 18 and timing V60 half writes against DSP reads.

## Current implementation choice

No driver yet. Test the stride interpretation first. Keep both CPU latches and four
independent cursors observable.
