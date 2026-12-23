---
system: dc
component: "AICA slots"
question: "What is the exact arithmetic of the amplitude envelope, the filter envelope, the low-pass filter and the ADPCM decoder?"
impact: high
impact_note: "every sound a title plays"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5252 — AICA: envelope, filter and ADPCM arithmetic

- **Question** — The envelope rate tables and step rule, the decay-level comparison, the filter envelope's interpolation between its five levels, the filter's fixed-point form and resonance, the ADPCM step table and clamp rules, the loop behaviour of the long-stream mode, and the low-frequency oscillator waveforms and depths.
- **Why it matters** — The plan (decision D10) makes the chip exact per sample.
- **What the references say** — The chip documentation gives the registers and curves in outline; the arithmetic is the reference emulator's.
- **How it could be settled** — A research agent describing the reference's arithmetic in our own words (plan ticket R-04); recordings from a console against synthetic samples.
- **Current implementation choice** — None. `top-aica` only decodes the register fields.
