---
system: gba
component: "What measured color transfer and temporal response profiles distinguish AGB, AGS-001, AGS-101 and OXY, and what presentation filter represents Game Boy Player"
question: "What measured color transfer and temporal response profiles distinguish AGB, AGS-001, AGS-101 and OXY, and what presentation filter represents Game Boy Player?"
impact: unrated
filed_from: "S-GBA-PPU (#468)"
---
# U-2643 — What measured color transfer and temporal response profiles distinguish AGB, AGS-001, AGS-101 and OXY, and what presentation filter represents Game Boy Player

- System: `gba`
- Component: PPU

## Question

What measured color transfer and temporal response profiles distinguish AGB, AGS-001, AGS-101 and OXY, and what presentation filter represents Game Boy Player?

## Why it matters

Accurate optional presentation without changing digital PPU results.

## What the references say

The model comparison in Nathan Altice’s Who Are You? Nintendo’s Game Boy Advance Platform identifies display types but provides no calibrated response curves. Confidence: single-source for each model's behavior, unknown for the hardware question. Reference pins are in the [PPU header](../../crates/top-agb-ppu/src/lib.rs).

## How it could be settled

Capture color patches and luminance step responses under defined illumination, panel brightness, temperature and external capture settings.

## Current implementation choice

Retain RGB555 output and use unfiltered presentation until calibrated profiles are available.

The same captures should show which columns the panel repeats when it widens a
Game Boy picture from 160 to 240 pixels. Until then the stretched view uses
nearest neighbour.
