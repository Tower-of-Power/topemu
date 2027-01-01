---
system: arcade
component: "Shot Rider CPU clock"
question: "Which clock feeds the Z80 in the epoxy block, and is its interrupt a level or a pulse?"
impact: medium
filed_from: "[Board research](../research/irem-m52/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6581 — Shot Rider CPU clock

## Question

Which clock feeds the Z80 in the epoxy block, and is its interrupt a level or a pulse?

## Why it matters

At 3.072 MHz the race countdown is slow and the game overruns its frames.

## What the references say

See the [source list](../research/irem-m52/README.md#evidence).
Reference [1] `travrusa.cpp:19-27,724` (single-source) sets 6 MHz by analogy with another game of the same maker and says so. It holds INT for all of VBlank because the countdown needs several interrupts.

## How it could be settled

Measure the clock pin of the block and the countdown length on video of an original cabinet.

## Current implementation choice

Use 6 MHz and the VBlank level for the Seibu sets, 3.072 MHz for the bootleg on Traverse USA hardware.
