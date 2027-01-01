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

## How it could be settled

Record line output of a board for each chip alone.

## Current implementation choice

Integer approximation of the values in [1]. Drum triggers are stored and have no sound.
