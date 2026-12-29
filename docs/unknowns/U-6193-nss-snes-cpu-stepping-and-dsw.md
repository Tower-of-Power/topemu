---
system: arcade
component: "NSS S-CPU stepping and $4100 DIPs"
question: "Is the NSS-01-CPU 5A22-02 stepping S-CPU-A or S-CPU-B, and how is cartridge DIP-switch address $4100/$4101 decoded?"
impact: medium
impact_note: "Affects DMA/HDMA errata selection and 16-bit reads of $4100 (such as ActRaiser)."
filed_from: "[SNES arcade hardware study](../research/snes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6193 — NSS S-CPU stepping and $4100 DIPs

## Question

Which `5A22-02` silicon stepping (`S-CPU-A` vs `S-CPU-B`) is fitted on
`NSS-01-CPU` boards, and how does the cartridge bus decode `$4100` (and
`$4101`) DIP-switch reads across `ROM-A`, `ROM-B` and `ROM-C` PCBs?

## Why it matters

Both `S-CPU-A` and `S-CPU-B` report version `2` in `RDNMI` (`$4210[3:0]`), yet
`S-CPU-A` exhibits the post-HDMA `BBADx=$00` DMA failure fixed in `S-CPU-B`
(`top-snes/src/board.rs`). On the DIP bus, MAME notes `nss_actr` performs a
16-bit read hitting `$4101`.

## What the references say

- `single-source` (MAME `nss.cpp:54,193,234,264`): documents `5A22-02`,
  `5C77-01`, `5C78-01` on `NSS-01-CPU` and a `DIPSW8` block on `ROM-A`/`ROM-B`/
  `ROM-C` carts.
- `single-source` (MAME `snes_m.cpp:422–426`): returns `DSW` only at `$4100`
  and comments out `$4101` (citing word reads in `nss_actr`).
- `single-source` (`fullsnes.htm:23029`): documents `$4100.R[7:0]` as cartridge
  DIP switches present on some NSS cartridges, without specifying `$4101`
  mirroring or unpopulated open-bus level.

## How it could be settled

Run the `S-CPU-A` `BBADx=$00` post-HDMA DMA probe on `NSS-01-CPU` hardware and
read `$4100–$41FF` across `ROM-A`, `ROM-B` and `ROM-C` boards (including
slots with no DIP block populated).

## Current implementation choice

No NSS driver yet. Pair NSS with `top_snes::Board::NtscShvc211` (`2/1/1`,
`S-CPU-A`) provisionally, and return cartridge DIPs on `$4100` with open bus
on `$4101` until verified.
