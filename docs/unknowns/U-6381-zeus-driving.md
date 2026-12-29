---
system: arcade
component: "Midway Zeus — Exotica ADC and feedback"
question: "What sequence samples the wheel and pedals, sets converter latency and controls force feedback?"
impact: high
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6381 — Exotica ADC and feedback

## Question

What sequence samples the wheel and pedals, sets converter latency and
controls force feedback?

## Why it matters

Immediate sampling hides calibration errors and can invert the steering
response.

## What the references say

E p. 10 and L p. 2 describe feedback and travel calibration. B
578–623,743–757,1192–1213,1275–1285 reports repeated writes but returns
current channel values.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Measure select, clock, completion and input positions across a conversion.
Observe feedback command lines with motor disconnected and test both polarity
settings.

## Current implementation choice

No Zeus driver yet. Use timestamped channel fixtures. Expose outputs for
inspection with physical actuation disabled.
