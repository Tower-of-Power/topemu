---
system: arcade
component: "Model 1 Geometry TGP connections"
question: "How are the two 5571 and two 5572 processors clocked and connected?"
impact: high
filed_from: "[Sega Model 1 hardware research](../research/model1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5774 — Geometry TGP connections

## Question

How are the two 5571 and two 5572 processors clocked and connected?

## Why it matters

Full geometry LLE needs per-chip program, data, transfer direction and pipeline latency.

## What the references say

**Documented**, `single-source` [references](../research/model1/README.md#references).
[D 195–215, 1264–1285] identifies two pairs and table wiring. [D 1824–1836] instantiates
only the game coprocessor. [V 1466–1625] describes list-level behaviour.

## How it could be settled

Trace chip enables, ROM addresses and interstage requests for one direct strip, one
transformed face and a viewport change. Compare producer and consumer counts at each
boundary.

## Current implementation choice

No driver yet. Require both geometry pairs to execute their programs. Unresolved routing
blocks the exact model and cannot be replaced by HLE.
