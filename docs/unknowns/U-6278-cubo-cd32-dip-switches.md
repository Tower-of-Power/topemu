---
system: arcade
component: "Cubo CD32 DIP switches"
question: "How many physical DIP switches exist on each Cubo CD32 revision, where are they read, and what is their polarity?"
impact: medium
impact_note: "defines DipBank declarations in top-arcade and boot fingerprint"
filed_from: "[Cubo CD32 hardware research](../research/cubo-cd32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6278 — Cubo CD32 DIP switches

## Question

How many physical DIP switches exist on each Cubo CD32 board revision (base
adapter vs expanded board), at which address or input port are they read, what
is each switch's active polarity, and what are the factory defaults per title?

## Why it matters

`top-arcade` binds `DipBank` selections directly into the machine identity and
savestate fingerprint, and exposes them to the operator UI. Wrong polarity or
switch count breaks cabinet settings and game-mode selection.

## What the references say

- **C5, C7** (`single-source`): WinUAE 3.6.0 notes and EAB threads refer to
  eight configurable switches (`Cubo Switch #1–8`).
- Exact mapping (which switches are universal vs title-defined, active-low vs
  active-high, and whether all 8 are physically fitted on early adapters) was
  not confirmed in the sources reviewed here.

See the [reference list](../research/cubo-cd32/README.md#7-references).

## How it could be settled

Inspect Cubo CD32 adapter/expansion PCB photos for physical DIP switch blocks
and read the DIP definitions in pinned `cubo.cpp` and WinUAE.

## Current implementation choice

No driver yet. Plan keeps `DipBank` unpopulated until exact bit positions,
polarity, and revision applicability are verified.
