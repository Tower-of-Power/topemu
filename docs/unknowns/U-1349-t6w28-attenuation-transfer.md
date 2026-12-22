---
system: ngp
component: "T6W28 attenuation"
question: "What levels do the attenuation codes produce under board load?"
impact: medium
impact_note: volume and balance
---
# U-1349 — T6W28 PSG attenuation transfer

- System: `ngp`
- Component: T6W28 stereo attenuators
- Impact: **medium**

## Question

What voltage does each of the 16 attenuation codes produce on each side under a known load, and how do multiple voices sum or clip?

## Why it matters

Quiet notes and sample playback through volume writes depend on fine gain steps. Per-side errors change the perceived pan.

## What the references say

See [T6W28 note 6 and references](../../crates/top-psg/src/t6w28.rs#behaviour-and-quirks). Near-2 dB spacing and mute at 15 are emulator consensus. ares uses a normalized exponential, MAME and RACE use nominal 2 dB steps rounded to model units, and Mednafen uses a coarser quantized table. No inspected source supplies measured T6W28 voltages for the 16 codes.

## How it could be settled

Sweep one stable voice through all codes on each side with the other voices muted. Capture chip outputs where accessible, and compare with jack levels at a fixed volume setting and load. Repeat with multiple active voices and with volume changes near the quiet end.

## Current implementation choice

Use the ares curve for the reference integer profile. Board gains and filters are U-1351.
