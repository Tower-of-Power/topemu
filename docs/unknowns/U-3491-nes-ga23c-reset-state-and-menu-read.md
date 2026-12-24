---
system: nes
component: "`GA23C` multicarts, mapper `45`"
question: "What do the outer registers of the `GA23C` hold after power-on and reset, and what do its cartridges return at `$5000-$5FFF`?"
impact: medium
impact_note: "with the wrong value, CHR-ROM shows one 1 KiB bank until the menu program sets the registers"
filed_from: "[MMC3 clone specification](../../crates/top-cart/src/nes/tier2/mmc3_clones.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3491 — Reset state and menu read of mapper 45

## Question

1. Which values do the four registers take at power-on, on a console reset and on a write to `$6001`?
   In particular, does register 2 start with its four low bits at 0 or at 1?
2. Which cartridges answer at `$5000-$5FFF`, and with which switch or pad settings?

## Why it matters

Register 2 sets how many CHR bank bits of the `MMC3` count. With 0, every CHR window shows the same 1 KiB. A program that draws before it writes the registers looks broken. The read selects one of several menus.

## What the references say

- [iNES Mapper 045](https://www.nesdev.org/wiki/INES_Mapper_045) (revision `22818`) says that a write to `$6001` resets the registers as a console reset does. It gives no reset value. `single-source`.
- The same page describes the read at `$5000-$5FFF` for one multicart: `D0` is 1 if the switch is at the position that the address selects. It also describes a second method, in which an upper address line disables the PRG-ROM. `single-source`.
- Two emulators set register 2 to `$0F` and the others to 0 (`ref: mesen2@b9fa69ddc6d0a331fb103fdb5eef6904305703c2:Core/NES/Mappers/Mmc3Variants/MMC3_45.h:40-47`, `ref: libretro-fceumm@fb919fb6fa881aaa6279b765d480220579e5c606:src/boards/mmc3.c:566-577`). The two can share an origin. `consensus`, not measured.

## How it could be settled

On a `GA23C` cartridge, read the CHR-ROM through the PPU directly after a cold start, after a reset and after a write to `$6001`. Read `$5010`, `$5020` up to `$5800` with each switch setting.

## Current implementation choice

Register 2 becomes `$0F` and the other three 0 in the three cases, as in both emulators (`crates/top-cart/src/nes/tier2/mmc3_clones.rs:239`, `crates/top-cart/src/nes/tier2/mmc3_clones.rs:321-328`). The `MMC3` then controls all CHR bank bits. Reads of `$5000-$5FFF` are open bus.
