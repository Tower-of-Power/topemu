---
system: nes
component: "Sugar Softec `UNL-8237`, mapper `215`"
question: "Does a reset change `$5000` and `$5007` of mapper `215`, and are its scrambling tables correct?"
impact: medium
impact_note: "a wrong table sends bank and interrupt writes to the wrong `MMC3` register, and a game hangs"
filed_from: "[MMC3 clone specification](../../crates/top-cart/src/nes/tier2/mmc3_clones.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3492 — Reset and scrambling tables of mapper 215

## Question

1. Does a loss of `M2` restore `$5000` and `$5007` to 0, as it restores `$5001` to `$0F`?
2. In scrambling mode 4, which `MMC3` registers do the CPU addresses `$A001`, `$C000` and `$C001` reach?
3. Is the index table of mode 1 correct? It is the inverse of the table of mapper `114` submapper 0,
   which has the same addresses.

## Why it matters

If `$5007` survives a reset, the start program writes through the scrambling of the previous game. In mode 4, the wrong table exchanges the interrupt latch and the interrupt reload.

## What the references say

- [iNES Mapper 215](https://www.nesdev.org/wiki/INES_Mapper_215) (revision `5704`) gives the start values of the three registers. It names only the outer bank register as restored by a loss of `M2`. `single-source`.
- One emulator also clears `$5000` and `$5007` on a reset (`ref: libretro-fceumm@fb919fb6fa881aaa6279b765d480220579e5c606:src/boards/8237.c:158-163`). `single-source`.
- Mode 4: the page sends `$A001` to `$C000`, `$C000` to `$A000` and `$C001` to `$C001`.
- Mode 4, against the page: two emulators send `$A001` to `$C001`, `$C000` to `$A000` and `$C001` to `$C000` (`ref: mesen2@b9fa69ddc6d0a331fb103fdb5eef6904305703c2:Core/NES/Mappers/Mmc3Variants/MMC3_215.h:20-30`, `ref: libretro-fceumm@fb919fb6fa881aaa6279b765d480220579e5c606:src/boards/8237.c:54-64`). [iNES Mapper 114](https://www.nesdev.org/wiki/INES_Mapper_114) (revision `4858`) gives the same mapping for its submapper 1, whose index table is the one of mode 4. So three sources disagree with the row, and an error in it is likely. `consensus` against the page.
- Mode 1: the page and the two emulators agree on the index table (`ref: mesen2@b9fa69ddc6d0a331fb103fdb5eef6904305703c2:Core/NES/Mappers/Mmc3Variants/MMC3_215.h:9-18`, `ref: libretro-fceumm@fb919fb6fa881aaa6279b765d480220579e5c606:src/boards/8237.c:42-52`). The table of `114` is also the same in its page and in both emulators. The relation between the two tables is therefore probably real, but no source cites a test.

## How it could be settled

On a mapper `215` cartridge, set each mode and write a different bank or latch through each of the eight addresses and indices. Observe the bank outputs and the first interrupt. Repeat after a reset of the console, without writing `$5007` again.

## Current implementation choice

A reset restores only `$5001` (`crates/top-cart/src/nes/tier2/mmc3_clones.rs:326`). Mode 4 follows the three sources that disagree with the page: `$A001` is the interrupt reload and `$C001` the interrupt latch. The other tables follow the page (`crates/top-cart/src/nes/tier2/mmc3_clones.rs:205-226`).
