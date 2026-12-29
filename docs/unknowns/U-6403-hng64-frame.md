---
system: arcade
component: "Hyper Neo Geo 64 Frame storage and display"
question: "How do the two CPU apertures map to render color, depth, clear and scanout pages?"
impact: high
filed_from: "[Hyper Neo Geo 64 study](../research/hyper-neogeo-64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6403 — Hyper Neo Geo 64 Frame storage and display

## Question

How do the two CPU apertures map to render color, depth, clear and scanout pages?

## Why it matters

Trails, CPU readback and mid-field page changes expose memory organization.

## What the references say

M 1274–1283 gives two 384 KiB windows. G 9–53, 1052–1116 and V 865–928, 1164–1169 use separate raster storage and tentative clear controls.

[Sources and line numbers](../research/hyper-neogeo-64/README.md#references).
Evidence is `single-source` unless marked otherwise. The answer remains `unknown`.

## How it could be settled

Write isolated byte lanes into both pages before and after blanking. Compare displayed pixels and CPU reads after drawing a single triangle. Toggle clear, scale and displacement independently.

## Current implementation choice

No driver yet. Track windows, visibility and pending clears separately. Avoid inferring depth width from capacity.
