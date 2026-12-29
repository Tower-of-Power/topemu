---
system: arcade
component: "Atomiswave switch sampling and video routing"
question: "Where and when are SW-1 and SW-2 sampled, and which RGB outputs carry sync in each mode?"
impact: high
filed_from: "[Sammy Atomiswave hardware research](../research/atomiswave/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5905 — Switch sampling and video routing

## Question

Where and when are SW-1 and SW-2 sampled, and which RGB outputs carry sync in
each mode?

## Why it matters

Incorrect straps can select the wrong scan rate or hide service entry.

## What the references say

S pp. 5–7,10 (official) specifies switch effects. F11 models a cable read,
which cannot identify the physical DIP signal.

See the [source key](../research/atomiswave/README.md#9-references).
M, C, G, F and W are `single-source` where cited.

## How it could be settled

Use a dual-rate capture device. Compare the four cold-boot combinations,
tracing PDTRA, Maple and G2 reads before the first SPG setup and after reset.
Check both connectors.

## Current implementation choice

No driver yet. Declare two operator switches. Compare SW-1 with DC cable sensing and keep SW-2
separate from momentary Test. Require trace evidence for pin routing.
