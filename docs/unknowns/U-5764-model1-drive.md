---
system: arcade
component: "Model 1 Drive and motion controllers"
question: "Which commands, checks and responses belong to steering and R360 controllers?"
impact: medium
filed_from: "[Sega Model 1 hardware research](../research/model1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5764 — Drive and motion controllers

## Question

Which commands, checks and responses belong to steering and R360 controllers?

## Why it matters

The steering self-test, throttle and motion interlocks affect cabinet start-up.

## What the references say

**Documented**, `single-source` [references](../research/model1/README.md#references).
[D 298–404, 712–776, 1953–1965] describes a motor Z80 and weight straps but models only
selected R360 exchanges. [D 1339–1439, 1758–1760] identifies different media coverage.

## How it could be settled

Use passive connector traces and service documentation with actuators isolated. Compare
start-up, steering limits, mode transitions and operator interlock changes. Identify motor
firmware by hash.

## Current implementation choice

No driver yet. Expose logical outputs only. Keep the two protocols separate and do not
synthesize safety confirmations.
