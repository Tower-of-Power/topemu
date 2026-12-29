---
system: arcade
component: "System C/C2 analog audio mixer and amplifier mute"
question: "What are the relative mixing gains of YM3438 left, VDP PSG, and uPD7759, and how do Port D mute and watchdog pins behave?"
impact: low
impact_note: "audio balance and TDA1518BQ mute transient"
filed_from: "[Sega Mega Drive-based arcade boards hardware research](../research/md-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6084 — System C/C2 mono mixing ratios, TDA1518BQ mute, and watchdog

## Question

What are the exact analog resistor-network gains and filtering of YM3438 left output, `315-5313` PSG output, and NEC µPD7759 `DAOUT` into the `TDA1518BQ` mono amplifier on System C and System C2 PCBs, and how do `315-5296` Port D bit 6 (`MUTE`) and bit 7 (`JP15` watchdog clock) behave?

## Why it matters

System C/C2 uses only the YM3438 left channel (right channel unconnected) mixed with the VDP PSG and (on C2) the µPD7759 9-bit current-sink DAC. Unmeasured gain weights cause speech or PSG cues to overpower or hide behind FM music, and ignoring the `MUTE` pin leaks power-on/reset pops.

## What the references say

MAME `segac2.cpp` (`7713cf7196a5f412c206117ce2c0d01320e5379f`, lines 593–604, 1938–1941, 1969, 1991–2004, `single-source`) maps Port D bit 6 to `TDA1518BQ` `MUTE` and bit 7 to `JP15` watchdog clock (both unemulated), leaves YM3438 right unconnected, and sets equal 0.50 mix weights for YM3438 left, PSG, and µPD7759 while referencing three YouTube PCB recordings of *Thunder Force AC* for balance.

## How it could be settled

Trace the mixing resistors and capacitors from YM3438, `315-5313`, and µPD7759 into the `TDA1518BQ` on a System C2 PCB and record isolated test tones from each chip.

## Current implementation choice

No driver yet. Sum YM3438 left, VDP PSG, and µPD7759 with provisional equal weights, honor Port D bit 6 mute gating at the digital output stage, and keep gain/filter curves separable for later characterization.
