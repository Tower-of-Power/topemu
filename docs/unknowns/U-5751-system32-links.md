---
system: arcade
component: "System 32 Direct pair and communication boards"
question: "How do paired boards arbitrate RAM, select roles and signal a link or DSP event?"
impact: medium
impact_note: "F1 Exhaust Note needs both boards in the reference configuration. Other driving sets use a different communication interface."
filed_from: "[System 32 research](../research/system32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5751 — System 32 Direct pair and communication boards

## Question

How do paired boards arbitrate RAM, select roles and signal a link or DSP event?

## Why it matters

F1 Exhaust Note needs both boards in the reference configuration. Other driving sets use a
different communication interface.

## What the references say

See the [source key](../research/system32/README.md#references).
Documented (single-source). [D 2441–2454, 3578–3588, 5630–5653, 5694–5708, 5846–5853,
5864–5871] distinguishes a standalone ROM board, direct pair, link types and a DSP with
unresolved signals. [N 166–211] models control bits.

## How it could be settled

Trace both ends during cold start, simultaneous writes, cable disconnect and a role change.
Identify fitted connectors, standalone revision and DSP select and interrupt lines
separately.

## Current implementation choice

No driver yet. Test a deterministic local pair and distinct link registers. Keep unverified
standalone, network and DSP configurations separate from the dual-monitor profile.
