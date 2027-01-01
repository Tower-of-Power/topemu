---
system: arcade
component: "Atari System 2 video memory"
question: "Does the board stretch T-11 cycles when the program uses video memory during display?"
impact: medium
impact_note: "Main processor speed during heavy screen updates"
filed_from: "[Atari System 2 research](../research/atari-system-2/README.md#9-timing-model)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6542 — Atari System 2 video memory

## Question

Does the board stretch T-11 cycles when the program uses video memory during display?

## Why it matters

Main processor speed during heavy screen updates.

## What the references say

The T-11 has a `READY` input for this purpose (DEC user's guide). MAME models no wait state and does
not say whether the board drives the pin. See the [source keys](../research/atari-system-2/README.md#references).

## How it could be settled

Read the schematic, or compare the length of a memory test on a board with the model.

## Current implementation choice

No wait states.
