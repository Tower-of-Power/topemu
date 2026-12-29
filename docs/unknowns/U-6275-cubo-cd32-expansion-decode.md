---
system: arcade
component: "Cubo CD32 expansion bus address decode"
question: "What 24-bit address ranges, bus widths, and autoconfig IDs do Cubo CD32 expansion registers occupy on the 182-pin bus?"
impact: high
impact_note: "blocks all expansion-mapped DIP, NVRAM, RTC, I/O, and PIC wiring"
filed_from: "[Cubo CD32 hardware research](../research/cubo-cd32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6275 — Cubo CD32 expansion bus address decode

## Question

Which 24-bit addresses, data-bus widths (8/16/32-bit `DSACK` sizing), mirror
masks, and Zorro II autoconfiguration entries (if any) are decoded by the Cubo
CD32 rear expansion card in `$200000..$9FFFFF`, `$E80000..$EFFFFF`, or
`$F00000..$F7FFFF`?

## Why it matters

`crates/top-cd32/src/map.rs` currently marks all three expansion ranges as
unanswered (`UNANSWERED = 0`). The static `Expansion` hook planned in P0 cannot
route Cubo registers until the exact address decode and port widths are
established.

## What the references say

- **C1, C3** (`consensus`): The rear expansion board connects to the retail
  CD32's 182-pin expansion connector.
- **C5, C8** (`single-source`): WinUAE 3.6.0+ and MAME `cubo.cpp` model
  additional Cubo hardware (DIPs, NVRAM, RTC, PIC, touchscreen), but neither
  driver's address map was read line-by-line during this session.

See the [reference list](../research/cubo-cd32/README.md#7-references).

## How it could be settled

Inspect the expansion board decode PAL/GAL/logic on a real PCB, and read the
address-map definitions in the pinned MAME `src/mame/amiga/cubo.cpp` and
WinUAE Cubo expansion source under CLEAN-ROOM.md.

## Current implementation choice

No driver yet. Do not guess expansion addresses; keep the `Expansion` hook
returning `UNANSWERED` until settled.
