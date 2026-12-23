---
system: a8
component: "410/1010 data recording"
question: "What mark/space transitions and erased intervals do real recorders produce around mixed tones and transport boundaries?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "SIO specification (issue #1836)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3338 — Tape recording boundary response

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

## Question

How do 410 and 1010 units reproduce interrupted tones or mixed periods
at cell boundaries? What regions are erased before or after a motor or
transport transition, including at the physical leader and reel end?
This concerns the write/read splice, as distinct from the normal playback
hysteresis and speed variation in U-3324.

## Why it matters

Custom recorders and interrupted saves can leave partial frames. An
overdub can also touch the end of a previously intact recording.

## What the references say

Atari's technical reference notes document uncertain post-record
waveforms for start/stop and continuous recording (official).
The Altirra Hardware Reference Manual describes the two-band
discriminator and a digital projection of the two tone frequencies
(single-source). Altirra 4.40's recorder saves completed POKEY bytes
and represents intervening motor-on gaps as marks instead of capturing
the analogue splice (single-source, sources in SIO quirks 46–49).

## How it could be settled

Capture SOD, motor, and playback DATA IN on a 410 and both 1010 revisions.
Repeat with a prerecorded control pattern, varying the stop or start
phase within a byte and at the leader. Compare the first and last
affected positions after rewinding.

## Current implementation choice

The specified project profile uses a 24-sample two-band projection,
immediate transport gating, overwrite of the traversed interval only
and a fixed virtual length limit. CAS export quantizes that logical track.
