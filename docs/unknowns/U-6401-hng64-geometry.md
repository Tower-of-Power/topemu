---
system: arcade
component: "Hyper Neo Geo 64 Transform and primitive setup"
question: "What arithmetic, state fields and clipping rules govern the geometry pipeline?"
impact: high
filed_from: "[Hyper Neo Geo 64 study](../research/hyper-neogeo-64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6401 — Hyper Neo Geo 64 Transform and primitive setup

## Question

What arithmetic, state fields and clipping rules govern the geometry pipeline?

## Why it matters

Perspective, lighting and visibility can change discontinuously at the near plane.

## What the references say

P 100–105, 169–172 identifies packages without a full pipeline assignment. G 169–355, 684–946, 983–1036 uses inferred matrices, partial flags and a first-vertex visibility check.

[Sources and line numbers](../research/hyper-neogeo-64/README.md#references).
Evidence is `single-source` unless marked otherwise. The answer remains `unknown`.

## How it could be settled

Render axis-aligned basis vectors with one parameter varied by one unit. Rotate vertex order through a plane crossing and sweep light strength, viewport offsets and indexed state independently.

## Current implementation choice

No driver yet. Retain raw packet state and test the signed-fraction interpretation. Keep precision and incomplete opcodes explicit.
