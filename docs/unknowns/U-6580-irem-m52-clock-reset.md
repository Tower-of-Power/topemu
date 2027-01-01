---
system: arcade
component: "M52 family clock and reset"
question: "What are the power-up phases of the dividers, the reset fan-out and the exact frame rate?"
impact: low
filed_from: "[Board research](../research/irem-m52/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6580 — M52 family clock and reset

## Question

What are the power-up phases of the dividers, the reset fan-out and the exact frame rate?

## Why it matters

Sets the first interrupt after reset and the long-term sound to picture ratio.

## What the references say

See the [source list](../research/irem-m52/README.md#evidence).
Reference [1] (single-source) derives 384 × 282 pixels at 6.144 MHz, which is 56.74 Hz. Its comment gives 56.75 Hz measured on a Moon Patrol board. Nothing gives phases.

## How it could be settled

Capture both crystals, VBlank, INT and reset during power-up.

## Current implementation choice

Start with zero RAM, phase zero and the derived rate.
