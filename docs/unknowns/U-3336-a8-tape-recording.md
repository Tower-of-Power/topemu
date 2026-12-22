---
system: a8
component: "Tape recording and audio track"
question: "How does a 410 or 1010 store what CSAVE sends, and what does the tape audio track play?"
impact: low
impact_note: "CSAVE and tape music do not work"
filed_from: "[SIO specification](../../crates/top-sio/src/lib.rs) (issue #1836)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3336 — Tape recording and audio track

## Question

What does the recorder put on tape while record is engaged, and what is heard from the audio track?

## Why it matters

A `CSAVE` cannot read back, and tapes with voice or music are silent.

## What the references say

The SIO specification says the position advances while record is engaged (quirk 37) and that the computer records the two-tone signal (quirk 39). It does not say:

- which signal the recorder samples from `DATA OUT` in two-tone mode, and how it turns tones into the stored level per sample;
- what happens to the old contents, the leader and the motor start and stop edges;
- what `DATA IN` carries while recording;
- the host form of a recorded tape (CAS chunks or samples), its length limit and when it is saved;
- anything about the audio track: its source in a CAS or other image, level and mix.

## How it could be settled

A research pass over the reference recorder model, written into the specification by someone who does not implement it.

## Current implementation choice

The recorder only plays. No record transport event and no tape audio exist.
