---
system: arcade
component: "Cubo CD32 hopper and ticket payout"
question: "Which Cubo CD32 revisions and games connect a coin hopper or ticket dispenser, and what are its control/sensor lines?"
impact: medium
impact_note: "blocks payout/prize behaviour and error handling on gambling titles"
filed_from: "[Cubo CD32 hardware research](../research/cubo-cd32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6282 — Cubo CD32 hopper and ticket payout

## Question

Which Cubo CD32 hardware revisions and titles (e.g. *Magic Number*, *Magic
Premium*, or other prize/gambling sets) interface with a coin payout hopper
or ticket dispenser, and what motor-drive, optical coin-out sensor, empty
switch, polarity, and timeout rules apply?

## Why it matters

Gambling/redemption software typically polls the hopper sensor and raises a
fatal payout error or cabinet tilt if the motor drives without sensor pulses
or if the sensor stays stuck.

## What the references say

- **C1, C3, C8** (`single-source`): Secondary listings place card/gambling
  releases (*Magic Number*, *Magic Premium*) on Cubo CD32, and MAME/Cubo
  summaries reference payout/hopper context in the wider Italian coin-op
  ecosystem. No public summary reviewed here confirms the exact Cubo hopper
  pinout, register, or which specific sets require one.

See the [reference list](../research/cubo-cd32/README.md#7-references).

## How it could be settled

Inspect expansion-board connectors on gambling-variant Cubo CD32 cabinets and
check pinned `cubo.cpp` and WinUAE for hopper device hookups.

## Current implementation choice

No driver yet. Plan isolates hopper hardware as a revision-gated P5 device
so base puzzle/quiz titles are unaffected.
