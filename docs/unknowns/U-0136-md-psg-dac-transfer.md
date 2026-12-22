---
system: md
component: "Integrated PSG attenuation DAC transfer"
question: "What voltage and summation does each PSG DAC code produce under the board's actual loading?"
impact: medium
impact_note: "sweep DAC codes, loading and multi-channel summation"
---
# U-0136 — Integrated PSG attenuation DAC transfer

- System: `md`
- Component: Integrated PSG attenuation DAC transfer
- Impact: **medium**

## Question

What voltage and summation does each PSG DAC code produce under the board's actual loading?

## Why it matters

The competing ladders diverge most at quiet settings and affect balance and volume-register sample playback.

## What the references say

- Nuked-PSG@d15a168c67 `ympsg.c:7–9,308–334` uses values from 1.0 down to 0.009 at index 14 and zero at 15. R42 reproduced these coefficients from the model output. Neither its source nor the inspected die reconstruction supplies voltage calibration for that table (`single-source` model).
- [Maxim's SN76489 notes](https://www.smspower.org/Development/SN76489) describe about 2 dB spacing at Mega Drive output (`single-source` board report). TI's conventional 2 dB law is for the discrete part.
- SEGAChips@1b378b45c8 `VDP/PSG/PSG_WikiEng/dac.md` traces a common SOUND terminal (`hw-measured` topology). The notes leave the DAC schematic incomplete.

## How it could be settled

Sweep one isolated channel through 0–15 at a stable period, capture the DAC output under known load and the board line/headphone response separately, and repeat with multiple active channels. Compare per-step differences, offsets, clipping and the debug override baseline.

## Current implementation choice

Use Nuked-PSG coefficients for the reference profile and retain the nominal progression for comparison. No code change or hack. See [PSG spec](../../crates/top-psg/src/lib.rs) and R42 review.
