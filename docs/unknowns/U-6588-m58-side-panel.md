---
system: arcade
component: "10-Yard Fight side panel position"
question: "Where does the panel bitmap start relative to the raster, and what is in its hidden columns?"
impact: low
filed_from: "[Board research](../research/irem-m52/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6588 — 10-Yard Fight side panel position

## Question

Where does the panel bitmap start relative to the raster, and what is in its hidden columns?

## Why it matters

Moves the field radar by a few pixels.

## What the references say

See the [source list](../research/irem-m52/README.md#evidence).
Reference [1] `m58.cpp:183,333` (single-source) skips the first and last byte of each line and aligns the panel to the right edge with a fixed vertical offset.

## How it could be settled

Compare with a photograph of a cabinet that shows all four corners.

## Current implementation choice

Follow [1].
