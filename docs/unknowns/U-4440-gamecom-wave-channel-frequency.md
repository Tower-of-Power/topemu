---
system: gamecom
component: "SM8521 sound generator"
question: "What is the exact step rate of a wave channel for a given period register, and what happens to its position when the period or the enable bit is written?"
impact: medium
impact_note: "pitch of all music that uses the wave channels"
filed_from: "[Game.com research note](../research/gamecom/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4440 — Wave channel frequency and phase

- **Question** — What is the exact step rate of a wave channel for a given period register, and what happens to its position when the period or the enable bit is written?
- **Why it matters** — The rate sets the pitch of every note, and the write behaviour sets clicks and phase.
- **What the references say** — MAME (commit `43299ee947b3`) steps one 4-bit sample at 2,764,800 / period Hz through 32 samples, the low half of each waveform byte first, and scales the output by volume / 31. It reloads the timer only when the channel steps, and plays a channel only while the master bit and the channel bit of the control register are both set. The source gives no origin for the constant.
- **How it could be settled** — The SM8521 datasheet, or a recording of a console playing a known period.
- **Current implementation choice** — The MAME rate, which is one sample for every 4 x period main-oscillator periods, marked `single-source (MAME)`. The period is taken when a pass of 32 samples starts. All 16 bits of the register pair count, as in MAME; a homebrew page describes a 12-bit pitch.
