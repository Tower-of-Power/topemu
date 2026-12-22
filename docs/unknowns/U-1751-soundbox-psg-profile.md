---
system: pcfx
component: "HuC6230 PSG revision and noise/LFO edges"
question: "Which A-profile PSG quirks carry over to HuC6230, including noise setting 31, LFO hold and zero periods?"
impact: medium
impact_note: "DDA bias, noise percussion and frequency modulation depend on these revision choices."
---
# U-1751 — HuC6230 PSG revision and noise/LFO edges

- System: `pcfx`
- Component: HuC6230 SoundBox
- Impact: **medium**

## Question

Which A-profile PSG quirks carry over to HuC6230, including noise setting 31, LFO hold and zero periods?

## Why it matters

DDA bias, noise percussion and frequency modulation depend on these revision choices.

## What the references say

NEC Device Notes Chapter 7 (official) specifies a five-bit DAC, two noise channels and an LFO, reserving several zero/extreme register values. Mednafen 1.32.1 (single-source) uses the HuC6280A profile at CPU/3 with defined counter behavior for those values. See the [SoundBox reference list](../../crates/top-core/src/pcfx/soundbox.rs) for revisions and locations.

## How it could be settled

Capture DDA plateaux across all 32 settings, noise edge spacing for rates 30 and 31, and the carrier tone across LFO enable and hold transitions.

## Current implementation choice

Configure the shared HuC6280A core with its `SoundBox` profile and mixer gain.
The specification also mentions an average waveform output without giving the
period at which it starts; it is not modelled, so very short periods are
integrated as they play.
