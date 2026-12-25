---
system: nes
component: "`AA6023`, mappers `268` and `224`"
question: "Do bits 6 to 4 of register `+2` keep or clear CHR `A16-A14` in NROM mode when they are 1?"
impact: medium
impact_note: "the wrong polarity shows the wrong 8 KiB CHR bank in every NROM mode game with more than 16 KiB CHR"
filed_from: "[AA6023 board specification](../../crates/top-cart/src/nes/tier2/aa6023.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3494 — Polarity of the CHR line enables of the AA6023

## Question

1. In NROM mode, does a 1 in bits 6 to 4 of register `+2` force CHR `A16`, `A15` and `A14` to 0, or does a
   0 do that?
2. Do the bits act on the CHR lines at all times, or on the value of bits 3 to 0 at the moment of the
   write?

## Why it matters

All registers are 0 at power-on. With one polarity a program that never writes these bits can use 128 KiB CHR, with the other only 16 KiB.

## What the references say

- [NES 2.0 Mapper 268](https://www.nesdev.org/wiki/NES_2.0_Mapper_268) (revision `24799`) calls the bits a mask that is ANDed with CHR `A16-A14`. Taken literally, a 1 keeps the line. `single-source`.
- The vendor data sheets linked from that page, `AA6023A` V1.2 and `AA6023B` V1.0, call the bits enable signals of the three lines and mark them active low, so a 0 keeps the line. Both say so in the description of register 2. This is vendor documentation, but outside the vendors that the `official` level lists: `single-source`, because the second sheet repeats the first.
- One emulator clears the lines whose bit is 1, as the data sheets say. It does so when the register is written, with the bits of the previous write (`ref: libretro-fceumm@fb919fb6fa881aaa6279b765d480220579e5c606:src/boards/268.c:113-121`). `single-source`.
- Another emulator ignores the three bits (`ref: mesen2@b9fa69ddc6d0a331fb103fdb5eef6904305703c2:Core/NES/Mappers/Mmc3Variants/MMC3_Coolboy.h:43-47`).

## How it could be settled

On a cartridge with 256 KiB CHR-RAM, set NROM mode. Fill the CHR banks 0 to 15 with different tiles, then write `$0F`, `$1F`, `$2F` and `$4F` to register `+2` and see which bank appears.

## Current implementation choice

The data sheets win: a 1 forces the line to 0, at all times (`crates/top-cart/src/nes/tier2/aa6023.rs:232-233`).
