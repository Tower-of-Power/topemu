---
system: gamecom
component: "SM8521 sound generator"
question: "What are the relative levels of the DAC and the tone channels at the output, and which filter follows them?"
impact: medium
impact_note: "balance between samples and music"
filed_from: "[Game.com research note](../research/gamecom/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4442 — DAC level, mixer and output filter

- **Question** — What are the relative levels of the DAC and the tone channels at the output, and which filter follows them?
- **Why it matters** — Most titles play samples through the DAC register over the tone channels.
- **What the references say** — MAME (commit `43299ee947b3`) marks its converters as unknown parts, mixes the 8-bit DAC at 0.5 and each wave channel at 0.25, and lets a DAC write through only when the control register enables the DAC and no tone channel. Its notes say that sample playback has the wrong speed in places.
- **How it could be settled** — Recordings at the headphone jack and at the chip pin, with one source active at a time.
- **Current implementation choice** — `Output::mix` uses the MAME ratio: the DAC at full scale is as strong as both wave channels at full level. No filter is applied.
