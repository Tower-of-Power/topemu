---
system: arcade
component: "Irem sound board ports and analogue part"
question: "What do the unused port 2 bits read, and what are the exact levels of the mix?"
impact: low
filed_from: "[Board research](../research/irem-m52/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6591 — Irem sound board ports and analogue part

## Question

What do the unused port 2 bits read, and what are the exact levels of the mix?

## Why it matters

Affects balance between speech and tones. A disassembly of the Moon Patrol and 10-Yard Fight sound programs shows no direct read of port 2, so its value should not matter.

## What the references say

See the [source list](../research/irem-m52/README.md#evidence).
Reference [1] `irem.cpp:160,192,466-540` (single-source) reads port 2 as zero, although a comment there says that 10-Yard Fight reads the port and that P21 has a 4.7k pull-up to +5 V. It mixes the small board through its resistor and filter values, and gives the large board equal gains. It has the drum circuit only for the later M62 board.

Against MAME 0.289, over the first 33 seconds with a coin and a start, pitch and spectrum agree for both boards. Moon Patrol is about 5.5 dB louder here, in all sounds alike. 10-Yard Fight is not uniform: 10 to 12 dB louder in the first sounds of a game and about 2 dB louder in the sounds that follow. Two causes are possible and not separated: the equal gains of the large board in [1], and the volume steps of the AY-3-8910, which depend on its load ([U-1150](U-1150-nes-ay-low-level-dac-and-phase.md)) and which this board loads with 470 Ω.

## How it could be settled

Record line output of a board for each chip alone.

## Current implementation choice

Integer approximation of the values in [1]. The large board keeps the balance of tones and speech of the small one. Drum triggers are stored and have no sound.
