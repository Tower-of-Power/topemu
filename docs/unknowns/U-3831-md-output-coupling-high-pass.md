---
system: md
component: "Board output filter"
question: "What are the low-frequency corners of each Mega Drive output, without the recording interface and with a known load?"
impact: low
impact_note: "bass below about 40 Hz and removal of the DC pedestal"
filed_from: "[Output filter specification](../../crates/top-audio/src/md/filter.rs) (issue #133)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3831 — Output coupling corners

## Question

What are the coupling corners of each board and connector, separated from the coupling of the recording interface?

## Why it matters

Every board couples its output through capacitors, so a real console removes DC and thins the deepest bass. The corner depends on the load, which no recording states.

## What the references say

- MDFourier recordings of 2020-06-14 (`hw-measured` for board, load and recording interface together). The decay of the PSG mean level after a tone starts fits two first-order corners. Model 1 files give 11 to 21 Hz for the upper corner and 7 to 10 Hz for the lower; the VA3 AV jack gives about 7 and 6 Hz. The four LM324 boards do not fit this shape (residual 5 to 8 percent).
- MDFourier report §5.2 (`hw-measured`): on VA3, AV is about 3 dB above headphones near 30 Hz.
- Emulators disagree: BlastEm has no high-pass, ares uses 20 Hz first order, and Genesis Plus GX removes DC in its resampler (each `single-source`).

## How it could be settled

Measure a step from the DAC at the jack with a DC-coupled oscilloscope, unloaded and with 32 Ω, 10 kΩ and 47 kΩ loads.

## Current implementation choice

No high-pass, as in BlastEm. The specification reserves no state for one.
