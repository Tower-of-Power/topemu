---
system: arcade
component: "System 32 Colour and priority"
question: "Which mixer modes produce highlight or grayscale and how are ties, shadow and alpha rounded?"
impact: medium
impact_note: "Bright surfaces, fades and tied road objects can show the wrong layer or colour."
filed_from: "[System 32 research](../research/system32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5732 — System 32 Colour and priority

## Question

Which mixer modes produce highlight or grayscale and how are ties, shadow and alpha
rounded?

## Why it matters

Bright surfaces, fades and tied road objects can show the wrong layer or colour.

## What the references say

See the [source key](../research/system32/README.md#references).
Documented (single-source). [V 1813–1839, 1972–2065] differs from [V2 1790–1807, 1878–1930,
2079–2195] on groups and reverse blends. The latter halves shadow but lacks a distinct
highlight transfer and leaves grayscale open.

## How it could be settled

Capture ramps with equal priorities, adjacent pens 7 and 8, both offset flags, each blend
factor and shadows above and below a blended pair. Compare digital and analog output.

## Current implementation choice

No driver yet. Use the later priority rules, signed offsets and post-blend halving. Keep
separate highlight gain unassigned.
