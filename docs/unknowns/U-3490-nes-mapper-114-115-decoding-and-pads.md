---
system: nes
component: "`MMC3` clones, mappers `114` and `115`"
question: "What do the solder pads of mapper `115` select, and which addresses reach the `$6000` registers of mapper `114`?"
impact: low
impact_note: "the pads choose between variants of one cartridge; the mask matters only to unusual addresses"
filed_from: "[MMC3 clone specification](../../crates/top-cart/src/nes/tier2/mmc3_clones.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3490 — Solder pads of mapper 115 and register decoding of mapper 114

## Question

1. What does each of the three pads read at `$6002` mean on mapper `115`, and what is the factory
   setting of each cartridge?
2. Which address lines does mapper `114` decode for `$6000` and `$6001`?
3. How does a mapper `114` board reach more than 256 KiB PRG-ROM, if one exists?

## Why it matters

A program that reads the pads can start a different menu or language. With a wrong mask, a stray write changes the PRG-ROM bank.

## What the references say

- [iNES Mapper 115](https://www.nesdev.org/wiki/INES_Mapper_115) (revision `21614`) gives the address, the mask `$E003` and the three data bits. It does not say what a value selects or which value a cartridge has. `single-source`.
- [iNES Mapper 114](https://www.nesdev.org/wiki/INES_Mapper_114) (revision `4858`) calls its mask `$E001` probable for both registers. Its PRG-ROM register has four 16 KiB bank bits. `single-source`.
- One emulator advances the pad value on each console reset, which shows that it has no fixed value (`ref: libretro-fceumm@fb919fb6fa881aaa6279b765d480220579e5c606:src/boards/mmc3.c:905-924`). For `114` it separates the two registers by `A0` and accepts all of `$6000-$7FFF` (`ref: libretro-fceumm@fb919fb6fa881aaa6279b765d480220579e5c606:src/boards/mmc3.c:848-861`). The second point agrees with the page. `single-source`.

## How it could be settled

Read `$6002` on each mapper `115` cartridge and note the pads on the board. On a mapper `114` cartridge, write different banks to every address line combination in `$4020-$7FFF` and see which write takes effect.

## Current implementation choice

The pads read as 0 on `D2-D0`, and `D7-D3` float (`crates/top-cart/src/nes/tier2.rs:2481-2483`). Mapper `114` uses the mask `$E001` (`crates/top-cart/src/nes/tier2/mmc3_clones.rs:308-315`), and a PRG-ROM above 256 KiB is refused.
