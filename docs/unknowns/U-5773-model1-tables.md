---
system: arcade
component: "Model 1 TGP table and data ports"
question: "What values appear at table endpoints, exceptional exponents and empty data sockets?"
impact: high
filed_from: "[Sega Model 1 hardware research](../research/model1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5773 — TGP table and data ports

## Question

What values appear at table endpoints, exceptional exponents and empty data sockets?

## Why it matters

An angle or reciprocal error can move a collision boundary or change clipping.

## What the references say

**Documented**, `single-source` [references](../research/model1/README.md#references).
[T 183–292] applies an unconfirmed angle correction and wraps populated data. [D
1287–1331, 1799] distinguishes missing data from a zero-filled region.

## How it could be settled

Measure all octants around axis boundaries, both coefficient ports for alternating
exponent parity and page changes with populated and empty sockets. Record table member
hashes.

## Current implementation choice

No driver yet. Use supplied lookup regions. Keep correction and empty-bus hypotheses out
of the media.
