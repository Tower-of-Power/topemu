---
system: arcade
component: "Atari LETA counters"
question: "What does the resolution bit change, and how many counts does one turn of each wheel give?"
impact: medium
impact_note: "Steering feel in the three driving games"
filed_from: "[Atari System 2 research](../research/atari-system-2/README.md#7-controls)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6549 — Atari LETA counters

## Question

What does the resolution bit change, and how many counts does one turn of each wheel give?

## Why it matters

Steering feel in the three driving games.

## What the references say

MAME keeps the bit but does not use it. For *720* it documents 144 counts per turn, read at two
counts per tooth. For the wheels it only has a sensitivity for host devices. See the [source keys](../research/atari-system-2/README.md#references).

## How it could be settled

Turn a wheel by one turn in the service mode of each game and read the counter. Repeat with the bit
changed.

## Current implementation choice

The bit is stored and has no effect. A host control gives the speed of a wheel. At full deflection
the wheel makes four counts in a field, and its counter changes at most once in 104 lines. The stick
of *720* follows the direction of a host control by at most three counts in 104 lines, a turn in 12
fields.
