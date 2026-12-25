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
- **What the references say** — The sources disagree by a factor of four. Sharp's SM8521 data sheet (pp. 41, 42) gives one step of a wave as the time constant less one, in periods of a clock it names fCK, the main clock (p. 42 prints `Period = fCK(n-1)`), and p. 44 requires `MOVW` writes and forbids constants of 0 and 1. Page 43 also says waveform registers can be read or written only while the channel is disabled. MAME (commit `43299ee947b3`) steps one sample at 2,764,800 / period Hz, which is four main periods for each count, and gives no origin for the constant. The Furnace tracker counts periods of main/2 with one added to the constant, and says that its core needs a hardware test.
- **How it could be settled** — A recording of a console playing a known constant. The note table of the firmware would also tell: only one of the readings puts it on standard pitch.
- **Current implementation choice** — The data sheet: a sample lasts the time constant less one, in main-oscillator periods, with 12 bits of constant. A constant of 0 or 1 holds the channel (`inferred`).
