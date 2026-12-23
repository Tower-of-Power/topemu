---
system: a8
component: "410/1010 program audio"
question: "What gain and switching transients reach AUDIO IN, and what happens to recorded program audio during a data overdub?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "SIO specification (issue #1836)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3339 — Tape program-audio response

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

## Question

What are the measured gain, filtering, motor transitions and residual
program audio of a 410 or 1010, including in an overwritten interval?

## Why it matters

A digital soundtrack mix can reproduce timing without capturing exact
loudness, clicks, or what remains on the audio track after overdubbing.

## What the references say

Atari identifies the audio channel and SIO AUDIO IN (official).
The Altirra Hardware Reference Manual reports that MOTOR gates the
audio and rapid toggles can produce audible output (single-source).
Altirra 4.40 uses a 0.5 default mixer setting and replaces traversed
spans in a separate audio track with blank or data representations
(single-source, SIO quirks 51–52). The gain is an emulator setting.

## How it could be settled

Play calibrated stereo tones through a 410 and the 1010 variants.
Measure at AUDIO IN and at the computer output with a known POKEY
level, sweep MOTOR transitions and repeat after a controlled overdub.

## Current implementation choice

Use the specified half-gain mono source, mute overwritten regions
and omit motor clicks pending measurement.
