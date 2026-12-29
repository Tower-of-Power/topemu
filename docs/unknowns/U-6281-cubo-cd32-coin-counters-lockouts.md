---
system: arcade
component: "Cubo CD32 coin counters and lockouts"
question: "Do Cubo CD32 JAMMA adapters drive mechanical coin meters and lockouts, and on which lines and polarity?"
impact: low
impact_note: "cabinet bookkeeping outputs; non-blocking for gameplay"
filed_from: "[Cubo CD32 hardware research](../research/cubo-cd32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6281 — Cubo CD32 coin counters and lockouts

## Question

Which Cubo CD32 adapter/expansion revisions drive JAMMA coin counters (pins
8/J) and coin lockout coils (pins 9/K), which output register or port pins
control them, and what are their active polarity and pulse-duration specs?

## Why it matters

Real cabinets verify coin-meter pulse counts independently of software credit
counters, and lockouts reject coins while credits are full or during service
mode.

## What the references say

- **C1, C3** (`consensus`): The JAMMA adapter board adapts retail CD32 to a
  standard arcade cabinet harness.
- **C5, C8**: No reviewed summary explicitly specifies coin-meter or lockout
  output bit positions or driver transistors on the Cubo CD32 adapter.

See the [reference list](../research/cubo-cd32/README.md#7-references).

## How it could be settled

Inspect the JAMMA adapter board traces for pins 8/J and 9/K and check whether
pinned `cubo.cpp` or WinUAE models coin-counter output latches.

## Current implementation choice

No driver yet. Plan reserves output latch state in the expansion block (`[9]`)
without driving any unverified pins.
