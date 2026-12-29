---
system: arcade
component: "Hyper Neo Geo 64 Layer mixer"
question: "Which sources survive a translucent overlap and when are palette adjustments and alpha applied?"
impact: high
filed_from: "[Hyper Neo Geo 64 study](../research/hyper-neogeo-64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6413 — Hyper Neo Geo 64 Layer mixer

## Question

Which sources survive a translucent overlap and when are palette adjustments and alpha applied?

## Why it matters

The same priority order can give different hit effects, fades and holes.

## What the references say

V 604–622, 692–747, 843–946, 1317–1376 positions polygons between tile bands and associates one bit with both sprite blend and polygon palette.

[Sources and line numbers](../research/hyper-neogeo-64/README.md#references).
Evidence is `single-source` unless marked otherwise. The answer remains `unknown`.

## How it could be settled

Overlap three isolated primaries, sweeping tile priorities 15 and 16 and sprite groups 3 and 4. Toggle each blend bit and compare component values at saturation and half steps.

## Current implementation choice

No driver yet. Expose the winning source and blend operands for each comparison pixel. Keep priority independent of polygon Z.
