---
system: ngp
component: "Direct DACs"
question: "What are the physical side assignment, effective bits and write timing?"
impact: medium
impact_note: "PCM transfer and stereo"
---
# U-1350 — Neo Geo Pocket direct DAC transfer

- System: `ngp`
- Component: TLCS-900/H direct audio DACs
- Impact: **medium**

## Question

Which headphone side does each byte address reach on hardware? How many bits affect its converter, what transfer and polarity do they have, and when does the new held value become visible after each write beat?

## Why it matters

Changing the channel assignment reverses stereo samples. Discarding bits or changing the update edge affects quiet samples, panning and the PCM fixture.

## What the references say

See [NGP board audio notes 1–3 and references](../../crates/top-audio/src/ngp.rs#behaviour-and-quirks). The two addresses use byte writes across the stereo models. ares and MAME use `$A2=right`, `$A3=left`. Mednafen reverses them and RACE only renders `$A2`. ares holds and projects the full unsigned byte, Mednafen uses full-byte deltas, and MAME chooses an unverified 8-bit R-2R model. Secondary specifications claim 6-bit converters without identifying the ignored bits. The sources do not establish silicon resolution, readback or update latency.

## How it could be settled

Write isolated pulses at each address and identify the jack channel. Sweep all 256 codes and measure one-bit steps, ideally at a DAC node before coupling capacitors. At the jack, use a periodic return to a common reference code and measure transient levels. Compare isolated and consecutive byte writes, and compare an ordered byte pair with a TLCS word store at `$A2`.

## Current implementation choice

Use the ares side assignment, full-byte transfer, and independent holds. In the baseline the DAC stream sees the held codes at its native visits.

SND2 (#1003): a TLCS word store to `$A2` takes two byte beats on the 8-bit I/O page. The right hold changes on the first beat's effect tick and the left hold on the second's, so a PSG visit can fall between them.
