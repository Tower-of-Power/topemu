---
system: a5200 / a7800
component: "POKEY DAC load"
question: "How do chip revision and load change the four DAC weights and compression?"
impact: medium
impact_note: "multi-channel audio levels"
---
# U-1944 — POKEY DAC transfer across output loads

**Question** — How much do the four DAC weights and the static compression
curve vary with chip revision, supply and voltage loading on the audio pin?

**Why it matters** — A high steady volume on one channel compresses audible
signals on other channels. Using only their summed code misses unequal
bit weights.

**What the references say** — The 2026-01-02 Altirra Hardware Reference Manual
App. E pp.512–513 reports 800XL voltage measurements and an exponential
fit (hw-measured measurements, single-source fit). Altirra 4.40
`src/ATAudio/source/pokey.cpp:3513–3573` scales that fit by 2.1.
Atari800 c85992c7 `src/mzpokeysnd.c:41–68` uses a summed-code transfer
and MAME 83e7f7b5 `src/devices/sound/pokey.cpp:1312–1350` uses a
resistor model (single-source for each approximation).

**How it could be settled** — Sweep single- and multichannel gated codes
directly at the audio pin on multiple chip and board revisions. Compare
static levels with and without the ordinary board load.

**Current implementation choice** — Use the Altirra pin transfer,
quantized to the exact integer table in the POKEY header. Board gain,
coupling and resampling belong to the machine audio path.
