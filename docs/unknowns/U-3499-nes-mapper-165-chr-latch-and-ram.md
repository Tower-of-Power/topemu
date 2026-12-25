---
system: nes
component: "Waixing `MMC3` + `MMC2` latch board, mapper `165`"
question: "What are the exact PPU latch trigger window, deferred swap timing, `A12`-inversion interaction, and power-on latch state on mapper `165`?"
impact: low
impact_note: "the deferred `$FD0`/`$FE8` latch and 4 KiB CHR-RAM at bank `0` match the reference emulator"
filed_from: "[Mapper 165 board specification](../../crates/top-cart/src/nes/tier2/mapper165.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3499 — CHR latch timing and `MMC3` interaction on mapper 165

## Question

1. Does the latch trigger strictly on PPU address changes matching
   `(addr & $2FF8) == $0FD0` or `$0FE8`, and does the swap take effect on the
   next address change rather than after `/RD`?
2. Does `MMC3` `$8000` bit 7 (`CHR A12` inversion) affect register selection on
   real hardware, or is it ignored?
3. What are the power-on states of both latches?

## Why it matters

If a game relies on immediate post-read switching or `A12` inversion on a
specific tile, timing could differ by one fetch.

## What the references say

- [iNES Mapper 165](https://www.nesdev.org/wiki/INES_Mapper_165): notes that
  `R0`/`R1` and `R2`/`R4` drive the two 4 KiB halves, bank `0` is 4 KiB
  CHR-RAM, and games read `$xFD0`/`$xFE0` via `$2007` to toggle the latch.
  `single-source`.
- `Mesen2` (`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`,
  `Core/NES/Mappers/Mmc3Variants/MMC3_165.h:27-53`): defers the swap to the
  next VRAM address change, matches `(addr & 0x2FF8) == 0xFD0 | 0xFE8`,
  ignores `A12` inversion, and starts both latches cleared.

## How it could be settled

Test a mapper `165` PCB with controlled `$2006`/`$2007` reads across
`$xFD0–$xFEF` with `$8000.7` both clear and set.

## Current implementation choice

TopEmu follows `Mesen2`.
