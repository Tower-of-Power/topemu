---
system: arcade
component: "10-Yard Fight flipped picture"
question: "Is the flipped picture of the M58 the exact mirror image of the upright one?"
impact: low
filed_from: "[Board research](../research/irem-m52/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6589 — 10-Yard Fight flipped picture

## Question

Is the flipped picture of the M58 the exact mirror image of the upright one?

## Why it matters

Moves the field or the panel by a few pixels for the second player of a cocktail cabinet.

## What the references say

See the [source list](../research/irem-m52/README.md#evidence).
Reference [1] `m58.cpp:333` (single-source) gives the panel another vertical offset when the picture is flipped. It gives no reason.

## How it could be settled

Photograph the test grid of a cocktail cabinet in both orientations.

## Current implementation choice

The exact mirror image.
