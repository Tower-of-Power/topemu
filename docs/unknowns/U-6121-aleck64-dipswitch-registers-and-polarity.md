---
system: arcade
component: "Aleck 64 DIP switches"
question: "At what physical addresses, widths, and polarities are DIPSW1 and DIPSW2 exposed to the VR4300, and when are they sampled?"
impact: high
impact_note: "required for coinage, region/language, demo sound, and test mode"
filed_from: "[Seta Aleck 64 hardware research](../research/aleck64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6121 — Aleck 64 DIPSW1/DIPSW2 registers and polarity

## Question

What are the exact physical address, access width, bit ordering, active-low vs
active-high polarity, and latch/sampling behaviour of the two physical 8-bit
DIP switch banks (`DIPSW1` and `DIPSW2`) on E90 and E92 motherboards?

## Why it matters

`top-arcade::cabinet::DipBank` encodes DIP banks into the machine identity
fingerprint under ADR-0075 §2. Wrong polarity or bit mapping causes incorrect
coinage, language, or boot-time test mode.

## What the references say

- **MAME `aleck64.cpp`** (`single-source`) defines `DIPSW1` and `DIPSW2` in
  `IN0` using active-low masks across a 32-bit port word (e.g. `0x0700_0000`
  for coinage, `0x0040_0000` for language, `0x0020_0000` for demo sound).
- The exact physical bus address mapped to `IN0` and whether `DIPSW1`/`DIPSW2`
  are read directly via MMIO or forwarded via Joybus/PIF were not confirmed
  from primary hardware documentation in this session.

## How it could be settled

Verify the physical read address and byte lanes from pinned MAME
`aleck64.cpp`, `ares`, and hardware probes on both E90 and E92 motherboards.

## Current implementation choice

No driver yet. Declare `DIPSW1` and `DIPSW2` using `top-arcade::DipBank`
once physical mapping and polarity are confirmed.
