---
system: a8
component: "Tape recording and audio track"
question: "How does a 410 or 1010 store what CSAVE sends, and what does the tape audio track play?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "SIO specification (issue #1836)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3336 — Tape recording and audio track

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

## Question

What does the recorder put on tape while record is engaged, and what is heard from the audio track?

## Why it matters

A `CSAVE` needs a data track that `CLOAD` can read. Tapes with voice or music
need a separate input to the board mixer.

## What the references say

Quirks 46–52 of the recorder specification
give the sources, confidence levels and test vectors. Atari documents
two-tone serial recording and separate data and audio tracks
(official). Altirra 4.40 supplies the emulation baseline for releasing
DATA IN during record, overwrite and extension, CAS export, stereo
waveform imports, and the motor/transport gate on mixer output
(single-source). The spec defines the project choices for wire-level
capture, fixed-capacity state, audio routing and confirmed persistence.

## How it could be settled

The implementation contract is specified. The remaining hardware questions
are [U-3338](U-3338-a8-tape-record-boundaries.md) and
[U-3339](U-3339-a8-tape-audio-analog.md).

## Current implementation choice

Playback, recording and the recorder's audio output are implemented as in
quirks 36–52. Fitting them into the machine is the rest of #1836.
