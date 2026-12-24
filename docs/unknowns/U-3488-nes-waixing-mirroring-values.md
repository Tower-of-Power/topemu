---
system: nes
component: "Waixing `MMC3` clones, mappers `74` and `192`"
question: "Do the Waixing `MMC3` clones decode the values 2 and 3 of `$A000` as one-screen modes?"
impact: low
impact_note: "matters only to a program that writes 2 or 3 to `$A000`"
filed_from: "[MMC3 clone specification](../../crates/top-cart/src/nes/tier2/mmc3_clones.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3488 — One-screen mirroring on the Waixing MMC3 clones

## Question

Does bit 1 of a write to `$A000` select a one-screen layout on the boards of mappers `74` and `192`, or does the chip ignore it as the `MMC3` does?

## Why it matters

A program that uses the one-screen modes would show the wrong nametable page. The same clone chip may be on other Waixing boards.

## What the references say

- [iNES Mapper 074](https://www.nesdev.org/wiki/INES_Mapper_074) (revision `24258`) reports that one emulator treats the values 2 and 3 as one-screen modes, for all Waixing `MMC3` clones. The page does not say that the hardware does it. `single-source`.
- [iNES Mapper 192](https://www.nesdev.org/wiki/INES_Mapper_192) (revision `23950`) says that the registers resemble the `MMC3` and that unknown differences may exist. `unknown`.
- Two other emulators have no special mirroring rule in their code for these boards (`ref: mesen2@b9fa69ddc6d0a331fb103fdb5eef6904305703c2:Core/NES/Mappers/Mmc3Variants/MMC3_ChrRam.h:5-37`, `ref: libretro-fceumm@fb919fb6fa881aaa6279b765d480220579e5c606:src/boards/mmc3.c:793-800,1038-1045`).

## How it could be settled

On a cartridge of each board, write 0 to 3 to `$A000` and record `CIRAM A10` for the four combinations of PPU `A11` and `A10`.

## Current implementation choice

Only bit 0 counts: 0 is vertical and 1 is horizontal mirroring (`crates/top-cart/src/nes/mmc3.rs:271-277`, reached from `crates/top-cart/src/nes/tier2/mmc3_clones.rs:271-274`).
