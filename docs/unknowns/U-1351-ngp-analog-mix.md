---
system: ngp
component: "Board audio"
question: "How do PSG and DAC sources reach each output and at what gains?"
impact: medium
impact_note: routing and balance
---
# U-1351 — Neo Geo Pocket speaker and headphone mix

- System: `ngp`
- Component: Board audio
- Impact: **medium**

## Question

How do the two PSG outputs and the two DAC paths feed the headphone and mono speaker circuits? What are their relative gains, fold weights, filters and clipping levels by board and load? Can the DAC and PSG both reach the same output at once?

## Why it matters

The final balance and source selection affect both BIOS audio and in-game sound. Analog calibration also informs the canonical audio projection and its digest identity.

## What the references say

See [NGP board audio notes 4–5 and references](../../crates/top-audio/src/ngp.rs#behaviour-and-quirks). The Color's mono speaker and stereo jack are documented. ares selects one source family via `$B8`. MAME and Mednafen mix DAC with enabled PSG at differing gains in their own synthesizer units. RACE uses a mono additive path. The inspected sources supply no gain measurements or circuit-level fold weights.

## How it could be settled

Run left-only and right-only PSG tones and DAC steps at matched frequencies. Measure at the stereo jack, then at the speaker terminals with the normal speaker connected. Record the revision, volume position, load and jack state. Repeat through mode switches with both sources programmed, compare relative RMS levels, and sweep frequency and amplitude to identify coupling, clipping and any bleed.

## Current implementation choice

The reference projection uses ares source selection and normalization with stereo output. An equal-weight average for a provisional speaker projection is a digital model choice. Physical gains and filters remain open.
