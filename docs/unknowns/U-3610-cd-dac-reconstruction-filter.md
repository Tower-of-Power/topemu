---
system: md / mcd
component: "CD-DA and expansion PCM output filter"
question: "What is the analogue response after the 44.1 kHz DAC of each CD drive and PCM expansion, relative to an ideal reconstruction?"
impact: low
impact_note: high-frequency level of CD audio and expansion PCM
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3610 — Analogue response after the 44.1 kHz DACs

- System: `md`, `mcd` (the same question holds for every machine with a CD drive)
- Component: CD-DA and expansion PCM on the 48 kHz grid
- Impact: **low** — high-frequency level of CD audio and expansion PCM

## Question

`top_audio::CdResampler` converts a 44.1 kHz stereo source to the 48 kHz
canonical grid as an ideal band-limited reconstruction: flat to 18 kHz, with
images more than 80 dB down. What does the hardware do after its DAC? For each
drive or expansion: the order and corner of the output filter, any de-emphasis
that is applied without the disc asking for it, and the level relative to the
other sources at 1 kHz and at 10 kHz.

## Why it matters

A real output stage that rolls off below 20 kHz, or that lets images through,
sounds different from the ideal filter at the top of the band. The difference
is small next to the mix level between sources, which other unknowns cover.

## Current behaviour

The ideal reconstruction, for every source. No per-machine output filter is
applied after it.

## How to resolve

A spectrum of a full-scale sweep disc played by each machine, captured at the
line output with a known interface, against the same disc played by a
reference DAC.
