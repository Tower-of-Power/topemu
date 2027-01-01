---
system: arcade
component: "Atari System 2 mixer"
question: "What are the absolute levels, filters and clipping points of the three sound sources?"
impact: medium
impact_note: "Balance between music, effects and speech"
filed_from: "[Atari System 2 research](../research/atari-system-2/README.md#54-mixer)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6547 — Atari System 2 mixer

## Question

What are the absolute levels, filters and clipping points of the three sound sources?

## Why it matters

Balance between music, effects and speech.

## What the references say

MAME has notes on the amplifier stages: gain 6.556 after the YM3012, clipping at +13.5 V and −15 V,
gain 4.7 for speech and a final gain of 2.128. It then uses plain factors and no clipping. It also
says that the POKEY stage is simplified. See the [source keys](../research/atari-system-2/README.md#references).

## How it could be settled

Record each source alone at each mixer setting on a board.

## Current implementation choice

The plain factors of the reference with the documented resistor dividers, and clipping only at the
16-bit limit.
