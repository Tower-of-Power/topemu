---
system: arcade
component: "TMS5220C speech chip"
question: "How long does READY stay inactive after each strobe, and when does the first frame start after Speak External?"
impact: medium
impact_note: "Lost or repeated speech bytes, a click at the start of a phrase"
filed_from: "[Atari System 2 research](../research/atari-system-2/README.md#51-map)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6550 — TMS5220C speech chip

## Question

How long does READY stay inactive after each strobe, and when does the first frame start after Speak
External?

## Why it matters

Lost or repeated speech bytes, a click at the start of a phrase.

## What the references say

The data sheet gives ranges. MAME models 16 chip clocks for a write and has an option for a first
frame that starts as soon as the FIFO is half full. It took both from chip photographs and from
measurements by its contributors. See the [source keys](../research/atari-system-2/README.md#references).

## How it could be settled

Log `/WS`, `READY` and the audio pin on a board or on a chip with a microcontroller.

## Current implementation choice

16 clocks for a write, with a new try every 16 clocks while the FIFO is full. The first frame is
taken at the next frame boundary after the ninth byte.
