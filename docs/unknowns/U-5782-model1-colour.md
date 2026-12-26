---
system: arcade
component: "Model 1 Polygon colour and stipple"
question: "Which material, luminosity, shade and stipple rules are implemented in silicon?"
impact: medium
filed_from: "[Sega Model 1 hardware research](../research/model1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5782 — Polygon colour and stipple

## Question

Which material, luminosity, shade and stipple rules are implemented in silicon?

## Why it matters

Highlights, blinking symbols and translucent cockpit panels change even with identical
geometry.

## What the references say

**Documented**, `single-source` [references](../research/model1/README.md#references).
[V 826–847, 1068–1108, 1238–1270, 1387–1405] infers specular power, unlit descriptors,
parity and palette intensity. [V0 728–756, 945–969] suppresses highlights.

## How it could be settled

Sweep normal angle, power, descriptor modes, bit 15, programmed transfer ramps and both
checker phases over contrasting backgrounds. Sample RGB by pixel and frame parity.

## Current implementation choice

No driver yet. Keep raw palette, lookup RAM and coverage separate. Treat the newer
lighting path as provisional.
