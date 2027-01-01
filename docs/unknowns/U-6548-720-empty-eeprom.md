---
system: arcade
component: "720 Degrees"
question: "Does a real board start with an empty EEPROM?"
impact: medium
impact_note: "First start without kept settings"
filed_from: "[Atari System 2 research](../research/atari-system-2/README.md#8-eeprom)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6548 — 720 Degrees

## Question

Does a real board start with an empty EEPROM?

## Why it matters

First start without kept settings.

## What the references say

MAME hangs without the default image and notes that a sound processor at about 2.2 MHz avoids it.
That points at a race between the two processors. See the [source keys](../research/atari-system-2/README.md#references).

## How it could be settled

Start a board with an erased 2804.

## Current implementation choice

First use loads the default image of the ROM set. Starting empty is a test of the interleave, to be
run once the game plays.
