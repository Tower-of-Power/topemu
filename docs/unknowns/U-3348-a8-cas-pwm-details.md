---
system: a8
component: "CAS PWM chunks"
question: "What fills a PWM gap, which edge and bit order apply before pwms, and how is a turbo signal played?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "media module (issue #1836)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3348 — CAS PWM chunks

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

## Question

What level is the gap of `pwmc` and `pwml`, what are the edge and bit order before any `pwms`, how do widths round to tape samples, and does a turbo signal pass through the recorder's FSK demodulator?

## Why it matters

A turbo loader reads the edges; a wrong level or a filtered signal fails the load.

## What the references say

The media specification gives the chunk layouts and the default rate of 2000 Hz. It does not give the rest, and it has no turbo recorder unit.

## How it could be settled

A research pass over the reference tape image and recorder models.

## Current implementation choice

Mark gap; rising edge and least significant bit first; edges at the rounded running total of the chunk; the levels feed the ordinary recorder demodulator.
