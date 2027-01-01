---
system: arcade
component: "Atari System 2 sound processor"
question: "Is the 244.14 Hz interrupt of the 6502 a divider of its own or a tap of the video counters?"
impact: low
impact_note: "Tempo by less than two percent, phase between music and picture"
filed_from: "[Atari System 2 research](../research/atari-system-2/README.md#52-interrupts-and-handshakes)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6543 — Atari System 2 sound processor

## Question

Is the 244.14 Hz interrupt of the 6502 a divider of its own or a tap of the video counters?

## Why it matters

Tempo by less than two percent, phase between music and picture.

## What the references say

MAME divides 20 MHz by 81,920. Its source list names the interrupt only as periodic. See the [source keys](../research/atari-system-2/README.md#references).

## How it could be settled

Measure the IRQ pin of the 6502 and the vertical sync together.

## Current implementation choice

A free divider from the 20 MHz crystal that starts at power-on.
