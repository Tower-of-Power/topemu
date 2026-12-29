---
system: arcade
component: "Hyper Neo Geo 64 Raster timing"
question: "Which counters and dividers set field parity, timing and blank intervals in each display mode?"
impact: high
filed_from: "[Hyper Neo Geo 64 study](../research/hyper-neogeo-64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6410 — Hyper Neo Geo 64 Raster timing

## Question

Which counters and dividers set field parity, timing and blank intervals in each display mode?

## Why it matters

Frame deadlines, raster IRQs and interlace presentation depend on actual sync.

## What the references say

P 307–312 reports variable sync on Warriors Rage (hw-measured for that setup). H 219–230 and V 1388–1420 use a doubled grid and two empirical rates.

[Sources and line numbers](../research/hyper-neogeo-64/README.md#references).
Evidence is `single-source` unless marked otherwise. The answer remains `unknown`.

## How it could be settled

Capture dot source, H/V sync and register writes across logo, service, 448-row and 432-row modes. Count half-lines and locate the first active dot after blanking.

## Current implementation choice

No driver yet. Keep aperture writes and field deadlines separate. Use the published rates only for comparison.
