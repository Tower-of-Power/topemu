---
system: arcade
component: "Cubo CD32 boot and service mode"
question: "How does Cubo CD32 enter operator test/service mode at boot, and is it purely software-polled or gated by adapter hardware?"
impact: medium
impact_note: "required for operator menu, bookkeeping, and DIP testing"
filed_from: "[Cubo CD32 hardware research](../research/cubo-cd32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6272 — Cubo CD32 boot and service mode

## Question

How do Cubo CD32 titles enter operator test/service mode on power-up or during
play (holding Coin 1 at startup, a dedicated JAMMA Test pin, or an onboard
DIP switch), and does the adapter board perform any latching or reset gating?

## Why it matters

Accurate service-mode entry is essential both for cabinet operation and for
verifying DIP switches, coin inputs, audio tests, and bookkeeping persistence
without injecting artificial inputs or boot patches.

## What the references say

- **C8** (`single-source`): Public summary of MAME `cubo.cpp` notes that
  holding Coin 1 at startup enters service mode for Cubo CD32 games.
- **C5, C7** (`single-source`): WinUAE discussions also mention onboard Cubo
  DIP switches (`#1–8`), without stating in the reviewed summaries whether a
  DIP switch independently forces test mode.

See the [reference list](../research/cubo-cd32/README.md#7-references).

## How it could be settled

Check the pinned `cubo.cpp` input definitions and trace startup input polls on
*Candy Puzzle*, *Harem Challenge*, *Laser Quiz*, and *Magic Premium* against
operator manual descriptions if available.

## Current implementation choice

No driver yet. Plan exposes raw JAMMA Coin 1, Service, Test, and DIP states
with no boot-time input injection.
