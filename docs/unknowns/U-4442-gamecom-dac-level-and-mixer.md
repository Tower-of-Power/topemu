---
system: gamecom
component: "SM8521 sound generator"
question: "What are the relative levels of the DAC and the tone channels at the output, and which filter follows them?"
impact: low
impact_note: "balance between samples and music"
filed_from: "[Game.com research note](../research/gamecom/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4442 — DAC level, mixer and output filter

- **Question** — What are the relative levels of the DAC and the tone channels at the output, and which filter follows them?
- **Why it matters** — Most titles play samples through the DAC register over the tone channels.
- **What the references say** — Sharp's SM8521 data sheet (pp. 41, 43): a signed 4-bit sample is made sixteen times as large, multiplied by its level over 32, and the channels are added and go to an 8-bit converter. The D/A register goes to the converter when all channels are off. Software must keep the sum in range, and must ramp the output up to half the range and back. What a sum out of range does, and the filter after the pin, are not given. MAME (commit `43299ee947b3`) mixes three separate converters.
- **How it could be settled** — Recordings at the headphone jack and at the chip pin, with one source active at a time.
- **Current implementation choice** — `Sound` follows the data sheet. A sum out of range stops at the end of the range, and an output that is off is at 0 volts (both `inferred`). No filter is applied.
