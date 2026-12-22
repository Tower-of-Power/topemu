---
system: pcfx
component: "ADPCM divider and R10 timing"
question: "Which divider wins when KING and SoundBox disagree, and which edge applies an R10 write near HSYNC?"
impact: medium
impact_note: "Rate transitions can move nibbles between frames and change the last interpolated sample."
---
# U-1746 — ADPCM divider and R10 timing

- System: `pcfx`
- Component: HuC6230 SoundBox
- Impact: **medium**

## Question

Which divider wins when KING and SoundBox disagree, and which edge applies an R10 write near HSYNC?

## Why it matters

Rate transitions can move nibbles between frames and change the last interpolated sample.

## What the references say

NEC Device Notes §§2.3, 3.2 and 4.2 (official) synchronize R10 to the next falling HSYNC and constrain rate changes to reset. Mednafen 1.32.1 (single-source) applies R10 on write and derives the countdown and interpolation ratio from KING. PCFXemu models the HSYNC latch, but shares the same lineage. See the [SoundBox reference list](../../crates/top-core/src/pcfx/soundbox.rs) for revisions and locations.

## How it could be settled

Give both channels alternating positive and negative nibbles. Sweep the R10 write across the falling HSYNC and capture audio and KING transfer strobes with matched and mismatched dividers.

## Current implementation choice

Use the Mednafen event boundary and KING divider. Keep the current countdown on rate writes.
