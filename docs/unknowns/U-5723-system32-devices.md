---
system: arcade
component: "System 32 Security daughterboards"
question: "What are the externally visible reset, handshake, retention and interrupt timings of the V25 and FD1149 boards?"
impact: high
impact_note: "The protected sets need reliable communication during startup and play."
filed_from: "[System 32 research](../research/system32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5723 — System 32 Security daughterboards

## Question

What are the externally visible reset, handshake, retention and interrupt timings of the
V25 and FD1149 boards?

## Why it matters

The protected sets need reliable communication during startup and play.

## What the references say

See the [source key](../research/system32/README.md#references).
Documented (single-source). [D 401–416, 1263–1268, 2412–2430, 3300–3322, 3896–3918,
5747–5767, 5892–5904] identifies separate modules and limited observations. It gives no
general FD1149 peripheral contract.

## How it could be settled

Consult service schematics and compare reset, busy, dual-port access timing and blank edges
on working boards of each revision. Record timing and device identity only.

## Current implementation choice

No driver yet. Keep the two device families distinct and require validated media and an
exact model for each. Exercise bus wiring with synthetic peripherals only.
