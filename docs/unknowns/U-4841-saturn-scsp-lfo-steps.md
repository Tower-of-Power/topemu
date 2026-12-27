---
system: saturn
component: "SCSP LFO"
question: "Which divider phase survives LFORE and live frequency writes, and which noise bits reach pitch and amplitude?"
impact: medium
impact_note: "vibrato and tremolo"
filed_from: "[SCSP](../../crates/top-scsp/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4841 — Exact SCSP oscillator periods and waveform phases

## Question

When is the first phase advance after reset or a frequency change?
Does pitch noise invert the high bit, and which slot clocks separate
the two noise observations?

## Why it matters

A steady period can be correct while vibrato begins on the wrong sample.

## What the references say

Sega separates noise from the resettable waveforms and prints rounded
frequencies (official, ST-077-R2 pp. 76–79). The
[R-08 divider and waveforms](../research/saturn/scsp.md#low-frequency-oscillator)
give all 32 intervals, the 256 positions and their depths. Mednafen
and Ymir agree on steady periods. Mednafen finishes the old divider
interval and takes signed pitch noise directly. Ymir compares elapsed
time against the new interval and flips bit 7 (single-source each).

## How it could be settled

Use a constant source with square amplitude modulation and a ramp
with square pitch modulation. Release LFORE at several offsets within
a slow interval, then change LFOF from 00h to 1Fh mid-interval.
Measure the first edge and subsequent half-periods separately. Repeat
with noise on adjacent slots and compare pitch direction against the
two predicted bit polarities from the same reset.

## Current implementation choice

SCSP-04 follows Mednafen pending capture. Each slot finishes its current
interval before reloading LFOF, even while LFORE holds the phase at zero.
Pitch reads the signed low byte with bit zero cleared before the shared
noise register shifts. Amplitude reads the new byte with bit zero cleared.
The chip saves the phase and the remaining interval of every slot.
