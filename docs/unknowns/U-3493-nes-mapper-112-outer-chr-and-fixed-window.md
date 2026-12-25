---
system: nes
component: "Mapper `112`"
question: "Does mapper `112` have a CHR bank extension register at `$C000`, and which PRG-ROM does it show at `$C000-$FFFF`?"
impact: medium
impact_note: "without the register, a game with more than 256 KiB CHR-ROM shows wrong tiles"
filed_from: "[Mapper 112 specification](../../crates/top-cart/src/nes/tier2/mapper112.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3493 — Registers and fixed window of mapper 112

## Question

1. Is there a fourth register at `$C000`, with bit 8 of the four 1 KiB CHR banks in its bits 4 to 7?
2. Is `$C000-$FFFF` fixed to the last 16 KiB of PRG-ROM?
3. How many bits do the bank registers have? Does any board carry PRG-RAM?

## Why it matters

The loader takes its size limits from the register widths. A missing register shows the wrong tiles or refuses the file.

## What the references say

- [iNES Mapper 112](https://www.nesdev.org/wiki/INES_Mapper_112) (revision `23867`) lists three registers, at `$8000`, `$A000` and `$E000`. It says that the board resembles mapper `206` and that the registers appear to be scrambled. It does not describe `$C000-$FFFF`, sizes or RAM. `single-source`.
- [iNES Mapper 206](https://www.nesdev.org/wiki/INES_Mapper_206) (revision `23830`) fixes the last two 8 KiB banks. `single-source` for that board, and no evidence for this one.
- Two emulators have a register at `$C000`. Its bits 4, 5, 6 and 7 are bit 8 of the CHR banks at `$1000`, `$1400`, `$1800` and `$1C00`. Both keep all eight data bits and fix the last 16 KiB of PRG-ROM (`ref: mesen2@b9fa69ddc6d0a331fb103fdb5eef6904305703c2:Core/NES/Mappers/Ntdec/Mapper112.h:14-59`, `ref: libretro-fceumm@fb919fb6fa881aaa6279b765d480220579e5c606:src/boards/112.c:39-68`). They can share an origin. `consensus` for the register and the window.
- One of them also adds 8 KiB RAM at `$6000` (`ref: libretro-fceumm@fb919fb6fa881aaa6279b765d480220579e5c606:src/boards/112.c:69-75`). `single-source`.

## How it could be settled

Photograph a board and trace the CHR-ROM address lines `A18` and above. On a cartridge, write `$F0` to `$C000` and compare the tiles at `$1000-$1FFF`.

## Current implementation choice

The last 16 KiB are fixed, and all eight data bits are kept, except bit 0 of the two 2 KiB CHR banks. Bits 7-4 of `$C000` extend the four 1 KiB CHR banks, as in both emulators (`crates/top-cart/src/nes/tier2/mapper112.rs:73-97`). The loader accepts up to 512 KiB CHR-ROM and no RAM (`crates/top-cart/src/nes/tier2/geometry.rs:140`).
