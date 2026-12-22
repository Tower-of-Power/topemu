---
system: pcfx
component: "CD-DA line gain and mixer headroom"
question: "What are the measured gain, slew, mute and headroom of the line input and the complete analog mix?"
impact: medium
impact_note: "The relative level of disc music and generated sounds is audible. Large simultaneous signals expose clipping and fade differences."
---
# U-1750 — CD-DA line gain and mixer headroom

- System: `pcfx`
- Component: HuC6230 SoundBox
- Impact: **medium**

## Question

What are the measured gain, slew, mute and headroom of the line input and the complete analog mix?

## Why it matters

The relative level of disc music and generated sounds is audible. Large simultaneous signals expose clipping and fade differences.

## What the references say

NEC Device Notes §§2.2.2 and 6 (official) describe a line VCA with special endpoint steps and variable slew and give mix weights 1:1:1:2. Mednafen 1.32.1 (single-source) uses a linear CD gain up to one-half, smooths ADPCM gain independently and clips the final resampled audio. See the [SoundBox reference list](../../crates/top-core/src/pcfx/soundbox.rs) for revisions and locations.

## How it could be settled

Capture isolated left/right tone levels at all line and ADPCM volume settings, then step the gains and sweep the combined peaks.

## Current implementation choice

Use the fixed-point reference gain and summation described in the SoundBox spec.
