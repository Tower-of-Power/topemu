---
system: arcade
component: "Midway Zeus — Zeus 1 lighting and fog"
question: "How do vertex normals, light vector, Gouraud intensity and distance fog reach the pixel combiner?"
impact: high
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6352 — Zeus 1 lighting and fog

## Question

How do vertex normals, light vector, Gouraud intensity and distance fog reach
the pixel combiner?

## Why it matters

Flat shading can conceal missing light response or change translucent
silhouettes.

## What the references say

V 883–898,1119–1135,1382–1468 stores light components, leaves vertex lighting
inactive and treats a possible fog mode as source weighting.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Hold projected shape fixed while varying one vertex normal and reversing the
light. Sweep depth at constant Z pass and two background colours. Measure
intermediate and endpoint RGB ramps.

## Current implementation choice

No Zeus driver yet. Retain normals, light and factors. Mark constant-intensity
comparisons incomplete.
