---
system: arcade
component: "U64 programmer data"
question: "Which of the nine trailer bytes encode oscillator and watchdog fuses?"
impact: medium
filed_from: "[Midway MK hardware study](../research/midway-mk/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6485 — U64 programmer data

## Question

Which of the nine trailer bytes encode oscillator and watchdog fuses?

## Why it matters

An enabled watchdog changes program flow and sleep behavior.

## What the references say

Midway MK hardware study, lines 375–378 (single-source). The declared image is nine bytes longer than 2,048 little-endian words.

## How it could be settled

Compare programmer exports with independently recorded configuration bits.

## Current implementation choice

Include the trailer in the media identity, load only program words and use the PIC core default with watchdog disabled.
