---
system: arcade
component: "Cubo CD32 video standard and master crystal"
question: "Did Cubo CD32 cabinets ship exclusively as PAL hardware, or were NTSC consoles also converted?"
impact: medium
impact_note: "selects master crystal, vertical rate, and pot discharge lines"
filed_from: "[Cubo CD32 hardware research](../research/cubo-cd32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6270 — Cubo CD32 video standard and master crystal

## Question

Did C.D. Express convert only PAL retail Amiga CD32 consoles (`28,375,160 Hz`
master crystal, 50 Hz vertical rate), or were NTSC consoles
(`315,000,000 / 11 Hz`, 60 Hz) also fitted in any Cubo CD32 cabinet?

## Why it matters

The crystal determines the colour clock (`X / 8`), 68EC020 clock (`X / 2`),
CIA E clock (`X / 40`), field rate, line count (`312/313` vs `262/263`), and
Paula pot capacitor discharge lines (`8` vs `7`). Mixing PAL and NTSC changes
game speed, audio pitch, and timing against CD-DA playback.

## What the references say

- **C1, C2, C3** (`consensus`): Cubo CD32 originated in Milan, Italy for the
  European arcade market using stock retail CD32 units, where PAL was the
  overwhelming retail standard (`R6`).
- **C8, C10** (`single-source`): No public source reviewed here confirms
  whether any exported or late-production Cubo cabinet used an NTSC CD32.

See the [reference list](../research/cubo-cd32/README.md#7-references).

## How it could be settled

Inspect surviving Cubo CD32 cabinet PCB photos (crystal markings and base
console PAL/NTSC sticker) and compare with pinned `cubo.cpp` machine config
and WinUAE Cubo CD32 preset settings.

## Current implementation choice

No driver yet. Plan assumes PAL (`14,143` ticks per crystal on the
`401,310,000,000 Hz` `DomainId::Arcade` grid) until confirmed.
