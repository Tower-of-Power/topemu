---
system: nes
component: "Waixing boards, mappers `74` and `192`"
question: "How much PRG-RAM do the boards of mappers `74` and `192` carry, and does `$A001` protect it?"
impact: medium
impact_note: "a wrong rule can lose a saved game or block its writes"
filed_from: "[MMC3 clone specification](../../crates/top-cart/src/nes/tier2/mmc3_clones.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3489 — PRG-RAM of mappers 74 and 192

## Question

1. Which boards have PRG-RAM, how much, and with a battery?
2. Do bits 7 and 6 of `$A001` enable and write-protect it as on the `MMC3`, or is it always enabled?

## Why it matters

If the clone ignores `$A001`, a program that never enables the RAM works on hardware and loses its data here.

## What the references say

- [iNES Mapper 074](https://www.nesdev.org/wiki/INES_Mapper_074) (revision `24258`) and [iNES Mapper 192](https://www.nesdev.org/wiki/INES_Mapper_192) (revision `23950`) do not mention PRG-RAM or `$A001`. `unknown`.
- [MMC3 with CHR ROM and CHR RAM](https://www.nesdev.org/wiki/MMC3_with_CHR_ROM_and_CHR_RAM) covers the CHR side of these boards only. `unknown`.
- One emulator gives both boards 8 KiB (`ref: libretro-fceumm@fb919fb6fa881aaa6279b765d480220579e5c606:src/boards/mmc3.c:793-795,1038-1040`). `single-source`.
- Another `MMC3` clone is known to ignore the write-protect bit ([NES 2.0 Mapper 268](https://www.nesdev.org/wiki/NES_2.0_Mapper_268), revision `24799`, Notes), so the `MMC3` rule is not safe for a clone. `single-source`.

## How it could be settled

Trace the RAM enable on photographs or on a board of each type. Then write to `$6000-$7FFF` with each value of `$A001` bits 7 and 6 and read back.

## Current implementation choice

The `MMC3` rule applies (`crates/top-cart/src/nes/tier2.rs:2110`, `crates/top-cart/src/nes/mmc3.rs:232-234`). A file without a size gets 8 KiB, saved if the battery flag is set (`crates/top-cart/src/nes/loader.rs:1610`).
