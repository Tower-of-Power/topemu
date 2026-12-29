---
system: arcade
component: "RC2C05-01 and RC2C05-05 PPU protection"
question: "What $2002 ID bits do RC2C05-01 and RC2C05-05 drive, and does RC2C05-05 swap $2000 and $2001?"
impact: medium
impact_note: "protection verification on RC2C05-01 and RC2C05-05 kits"
filed_from: "[NES-based arcade boards hardware research](../research/nes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6161 — RC2C05-01 and RC2C05-05 status IDs and register swap

## Question

What exact lower-bit value does `RC2C05-01` return on `$2002` reads, does
`RC2C05-02` force bit 5 (`$3D` vs `$1D`) or only bits `4..0`, and does
`RC2C05-05` swap `$2000`/`$2001` or preserve normal `RP2C02` register order
while returning `$00` on `$2002 & $1F`?

## Why it matters

`RC2C05` register decoding and `$2002` status return values are part of the
PPU core contract in `top-ppu`. Getting the `$2000`/`$2001` swap or `$2002`
mask wrong breaks boot or corrupts rendering on affected Vs. kits and test
programs.

## What the references say

NESdev Wiki (`N2`), MAME (`M3`), and Mesen2 (`E1`) agree (`consensus`) on
`RC2C05-02` (`$3D` masked `$3F`, i.e., `$1D` in bits `4..0`), `RC2C05-03`
(`$1C` masked `$1F`), and `RC2C05-04` (`$1B` masked `$1F`) all swapping
`$2000`/`$2001`. For `RC2C05-01` (*Ninja Jajamaru-kun*), `N2` explicitly marks
the `$2002` signature unknown because the game does not read it. For
`RC2C05-05` (NES 2.0 code `$C`), `N2` notes `$00` on `$2002 & $1F` and
documents uncertainty over whether `$2000`/`$2001` remain unswapped or swapped
on real silicon (`single-source`).

## How it could be settled

Read `$2002` across idle and sprite-overflow frames and probe `$2000`/`$2001`
writes on verified physical `RC2C05-01`, `RC2C05-02`, and `RC2C05-05` chips.

## Current implementation choice

No driver yet. Plan swaps `$2000`/`$2001` on `RC2C05-01..04`, models
`RC2C05-02` (`$1D` on bits `4..0` while keeping sprite overflow in bit 5),
`RC2C05-03` (`$1C`), and `RC2C05-04` (`$1B`), and keeps `RC2C05-01` and
`RC2C05-05` explicitly marked provisional until verified.
