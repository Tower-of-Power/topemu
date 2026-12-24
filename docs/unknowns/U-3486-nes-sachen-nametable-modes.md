---
system: nes
component: "Sachen `SA8259A` and `74LS374N`, mappers `137` to `139`, `141`, `150` and `243`"
question: "Which nametable layout does each value of register 7 select on each Sachen board?"
impact: medium
impact_note: "a wrong rule shows the wrong nametable page on every screen that scrolls"
filed_from: "[Sachen board specification](../../crates/top-cart/src/nes/tier2/sachen.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3486 — Nametable modes of the Sachen register chips

## Question

1. Do bits 2-1 of register 7 have the same meaning on all `SA8259A` boards? If not, which boards
   exchange the values 0 and 1?
2. Which layout does simple mode (bit 0) give on mapper `137`?
3. Which page is single in the three-page layout of the `74LS374N`, which value selects it, and which
   page does the one-screen mode show?

## Why it matters

The chip drives `CIRAM A10`, so a wrong table puts the background in the wrong page. The two chips and
six mapper numbers share the question.

## What the references say

- [Sachen 8259](https://www.nesdev.org/wiki/Sachen_8259) (revision `23709`), for `138`, `139` and `141`: 0 is vertical mirroring, 1 is horizontal, 2 is pages 0-1-1-1, 3 is page 0. Simple mode is vertical. The page says that it takes its facts mainly from an emulator. `single-source`.
- [iNES Mapper 137](https://www.nesdev.org/wiki/INES_Mapper_137) (revision `20417`): 0 is horizontal and 1 is vertical, and simple mode is horizontal. The page calls this a deduction. Its only observation is that the one known game writes 1 and needs vertical mirroring. `single-source`.
- The [pinout page](https://www.nesdev.org/wiki/Sachen_SA8259A_pinout) exchanges PPU `A10` and `A11` at the chip on the mapper `137` board. That is a physical reason for the two tables, and it also predicts that simple mode differs. `single-source`.
- The older [Sachen mapper notes](http://cah4e3.shedevr.org.ru/%5Blst%5D-sachen-mappers.txt) disagree with the first page. They give one table for the `74LS374N` and for all four `SA8259A` boards: 0 is H, 1 is V, 2 is pages 0-1-1-1, 3 is one screen. `single-source`.
- [iNES Mapper 243](https://www.nesdev.org/wiki/INES_Mapper_243) (revision `5861`) and [iNES Mapper 150](https://www.nesdev.org/wiki/INES_Mapper_150) (revision `5081`) give another table for the `74LS374N`: 0 is pages 0-0-0-1, 1 is horizontal, 2 is vertical, 3 is page 1. `single-source`.
- Two emulators use the wiki tables for the normal `SA8259A` modes. They differ for simple mode on `137`: horizontal in `ref: mesen2@b9fa69ddc6d0a331fb103fdb5eef6904305703c2:Core/NES/Mappers/Sachen/Sachen8259.h:45-56`, vertical in `ref: libretro-fceumm@fb919fb6fa881aaa6279b765d480220579e5c606:src/boards/sachen.c:59-60`. On the `74LS374N` both show page 0 in one-screen mode, against the wiki, and the second one uses pages 0-1-1-1 for value 0 (`ref: mesen2@b9fa69ddc6d0a331fb103fdb5eef6904305703c2:Core/NES/Mappers/Sachen/Sachen74LS374N.h:46-51`, `ref: libretro-fceumm@fb919fb6fa881aaa6279b765d480220579e5c606:src/boards/sachen.c:266-271`). `unknown` for the disputed values.

## How it could be settled

On one board of each mapper number, write the values 0 to 7 to register 7 and record `CIRAM A10` while
PPU `A11` and `A10` step through their four combinations.

## Current implementation choice

`crates/top-cart/src/nes/tier2/sachen.rs:213-234` follows the wiki page of each board: `137` exchanges
the values 0 and 1 and has a horizontal simple mode, and the `74LS374N` shows page 1 for value 3.
