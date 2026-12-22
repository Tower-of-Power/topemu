---
system: pcfx
component: "ADPCM DAC quantization"
question: "How many retained predictor bits reach the converter, and where does the analog transfer saturate?"
impact: low
impact_note: "Low-level sample steps can reveal a different resolution and bias from an otherwise identical decoder."
---
# U-1749 — ADPCM DAC quantization

- System: `pcfx`
- Component: HuC6230 SoundBox
- Impact: **low**

## Question

How many retained predictor bits reach the converter, and where does the analog transfer saturate?

## Why it matters

Low-level sample steps can reveal a different resolution and bias from an otherwise identical decoder.

## What the references say

NEC Device Notes §§3.2, 4.3 and 4.5 (official) describe a 12-bit PCM code with three fractional arithmetic bits and also give a 0x200 ground code in the hold/reset descriptions. The inspected MiSTer HDL takes ten converter bits. Mednafen 1.32.1 (single-source) uses the centered predictor at full precision for gain multiplication. See the [SoundBox reference list](../../crates/top-core/src/pcfx/soundbox.rs) for revisions and locations.

## How it could be settled

Set steady gain, stimulate predictor increments smaller than a 10-bit DAC code, and measure repeated output steps and both saturation endpoints.

## Current implementation choice

Use the full signed predictor for the reference mixer, with a separately defined 12-bit offset-binary code for inspection.
