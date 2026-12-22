---
system: a2600
component: "TIA nominal pitch"
question: "What pitch does a listener hear from the gated and polynomial AUDC waveforms?"
impact: low
impact_note: tuning of buzzy tracker notes
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3130 — Nominal pitch of the gated and polynomial TIA waveforms

- System — `a2600`
- Impact — low — tuning of a tracker note on buzzy waveforms
- Source keys and contract — [ADR-0018 D10](../adr/0018-music-editor.md), `crates/top-tia/src/lib.rs` section 10

## Question

What pitch does a listener hear from a TIA waveform that has no single
period (AUDC 1, 2, 3, 7, 8, 9, 10 and F), and which register value should a
tracker note choose?

## Why it matters

The pure waveforms (AUDC 4, 5, 6, C, D and E) repeat with a period of 2, 6,
31 or 93 shifts, so their pitch is exact. The polynomial and gated ones only
have a mean rate of rising edges. A note on them is a timbre, but the editor
tunes it as if the mean rate were its pitch.

## What the references say

The TIA spec gives the shift logic, not a perceived pitch. The tracker table
`top_tia::audio::MEAN_CYCLE` comes from running that logic over its full
recurrence for every AUDC. Confidence is the stage logic's (single-source,
medium) because nothing measures a console.

## How it could be settled

Record real TIA output for each waveform and compare the dominant
frequency with the mean rate. Choose the tuning a composer expects, then
adjust the table.

## Current implementation choice

The compiler divides by the mean cycle of the waveform. It tunes AUDC 0 and
B to no pitch and leaves their divider unchanged.
