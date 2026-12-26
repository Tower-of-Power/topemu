---
system: arcade
component: "Model 1 MB86233 execution"
question: "What are exact ALU latencies, special values, rounding and control hazards?"
impact: high
filed_from: "[Sega Model 1 hardware research](../research/model1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5775 — MB86233 execution

## Question

What are exact ALU latencies, special values, rounding and control hazards?

## Why it matters

Unexpected flags, repeat counts or register forwarding can change every program's control
flow.

## What the references say

**Documented**, `single-source` [references](../research/model1/README.md#references).
[B 26–58, 76–80] gives flags and a clock divisor. [C 268–554, 980–1067, 1191–1230]
estimates floating timing and leaves control encodings incomplete.

## How it could be settled

Compare timed dependent and independent operations including simultaneous destinations,
repeat zero, call depth, halfway conversions, negative zero, subnormals, infinities and
out-of-range integers on a DSP test fixture.

## Current implementation choice

No driver yet. Use explicit raw bits and deterministic arithmetic. Flag unsupported
operations with PC and mode in diagnostics.
