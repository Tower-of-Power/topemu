---
system: pcfx
component: "ADPCM reset with a buffered word"
question: "Which pending increments, nibble positions and captured bytes survive a reset between two output ticks?"
impact: medium
impact_note: "The first samples after reset can expose stale deltas and affect clicks and gapless looping."
---
# U-1747 — ADPCM reset with a buffered word

- System: `pcfx`
- Component: HuC6230 SoundBox
- Impact: **medium**

## Question

Which pending increments, nibble positions and captured bytes survive a reset between two output ticks?

## Why it matters

The first samples after reset can expose stale deltas and affect clicks and gapless looping.

## What the references say

NEC Device Notes §3 (official) specify analog-ground output and reset decoder coefficients. Mednafen 1.32.1 (single-source) zeros the predictor/index on a rising reset bit while retaining the buffered word and the current interpolation count. Its system reset clears the buffered word but retains that count. See the [SoundBox reference list](../../crates/top-core/src/pcfx/soundbox.rs) for revisions and locations.

## How it could be settled

Assert and release one channel reset and then both resets at every nibble and interpolation position while logging the output staircase and KING transfers.

## Current implementation choice

Follow the reference reset edges, word consumption and pending increments. Leave reset-click suppression disabled.
