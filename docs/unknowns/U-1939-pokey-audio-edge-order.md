---
system: a5200 / a7800
component: "POKEY Audio edges"
question: "How are audio writes ordered against a waveform or filter edge?"
impact: medium
impact_note: "half-clock filter pulses"
---
# U-1939 — POKEY audio writes near a digital filter edge

**Question** — What is the silicon edge order when an AUDC/AUDCTL write, a
waveform update and a channel 3/4 filter sample occur within one clock?

**Why it matters** — Filter-based synthesis relies on half-clock pulses.
Live programming can change pulse width, polarity and phase.

**What the references say** — The 2026-01-02 Altirra Hardware Reference Manual
p.108 reports the differential path delay and short pulses. Altirra 4.40
`src/ATAudio/source/pokeyrenderer.cpp:548–645,748–834,1037–1106`
places normal waveform changes at integer clocks and filter changes
halfway between them. MAME 83e7f7b5
`src/devices/sound/pokey.cpp:710–823` updates high-pass state in its
single-clock device step (single-source model details).

**How it could be settled** — Synchronize the target and source timer
trains, then sweep filter enable and volume-only writes over each possible
relative pulse phase. Observe the audio pin before AC coupling.

**Current implementation choice** — Retain Altirra's half-clock filter
sample, integer-clock waveform update, forced-one disabled filter latch
and volume-only gate after XOR.
