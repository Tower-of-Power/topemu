---
system: saturn
component: "SCSP LFO"
question: "What are the exact SCSP oscillator periods in samples, and where do its waveforms start?"
impact: medium
impact_note: "vibrato and tremolo"
filed_from: "[SCSP](../../crates/top-scsp/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4841 — Exact SCSP oscillator periods and waveform phases

- **Question** — How many samples does one step of the low-frequency oscillator take for each LFOF value, how many steps has a period, and which value does each waveform have at step 0 and after LFORE? What generates the noise waveform?
- **Why it matters** — The rounded frequencies let long notes drift from the original.
- **What the references say** — The SCSP manual (ST-077-R2) prints rounded frequencies in table 4.21, from 0.17 Hz for LFOF 0 upwards, the waveforms in tables 4.22 and 4.23 and the depths in table 4.24 (official, rounded).
- **How it could be settled** — Find the integer periods that round to the printed frequencies, compare them with the reference emulator (plan ticket R-08), then record a console.
- **Current implementation choice** — None. The oscillator is not modelled yet.
