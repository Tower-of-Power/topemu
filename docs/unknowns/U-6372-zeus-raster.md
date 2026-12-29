---
system: arcade
component: "Midway Zeus — Zeus II projection and pixels"
question: "Which number formats, reciprocal bias, texture modes and depth writes apply to each raster operation?"
impact: high
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6372 — Zeus II projection and pixels

## Question

Which number formats, reciprocal bias, texture modes and depth writes apply to
each raster operation?

## Why it matters

Clipped mesh edges, fog and direct-colour overlays depend on these
distinctions.

## What the references say

H 244–250,407–453 and Z 1644–1710,1758–1870,1926–2048 combine TI packet floats
with direct register reinterpretation, differing projection biases and a
direct-colour path without an explicit depth update.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Compare unit vectors encoded both ways at each port. Sweep near Z, perspective
ramps, type 3, alpha 0/1/255 and overlapping equal-depth primitives. Read back
both planes.

## Current implementation choice

No Zeus driver yet. Keep raw port encodings and separate pixel operations.
Treat the observed biases as hypotheses only.
