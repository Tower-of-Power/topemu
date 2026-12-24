---
system: nes
component: "`AA6023`, mappers `268` and `224`"
question: "What do the bits of register `+5` of the `AA6023` do?"
impact: low
impact_note: "no cartridge that needs the register is known here; a board that uses it as `UNROM` would show the wrong PRG-ROM bank"
filed_from: "[AA6023 board specification](../../crates/top-cart/src/nes/tier2/aa6023.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3495 — Register 5 of the AA6023

## Question

1. With bit 4 set, which signals drive PRG `A18` and `A19`: CHR `A16` and `A17` alone, or each of them
   combined with CPU `A14`? Is the combination a logical OR?
2. What do bits 1-0 and 3-2 change?
3. Does the lockout bit of register `+3` also protect this register?

## Why it matters

With the OR, the upper 16 KiB of the CPU space always see the last bank and the lower 16 KiB a selectable one, as on an `UNROM` board. Without it, both halves switch.

## What the references say

- [NES 2.0 Mapper 268](https://www.nesdev.org/wiki/NES_2.0_Mapper_268) (revision `24799`): bit 4 selects a mode that uses CHR `A16` and `A17` as PRG `A18` and `A19`. It says that the use of bits 3 to 0 is unclear without extra hardware. `single-source`.
- The `AA6023A` V1.2 and `AA6023B` V1.0 data sheets, linked from that page, give the same lines, each written as "or A14", without saying how the two combine. They also list bits 1-0 as a choice between three compatible chip types, and bits 3-2 as a choice of the rule that selects CHR-ROM or CHR-RAM. The lockout list includes this register. `single-source`.
- One emulator stores the register and does not use it (`ref: libretro-fceumm@fb919fb6fa881aaa6279b765d480220579e5c606:src/boards/268.c:26-103,129-134`). Another has no such register (`ref: mesen2@b9fa69ddc6d0a331fb103fdb5eef6904305703c2:Core/NES/Mappers/Mmc3Variants/MMC3_Coolboy.h:5-9`).

## How it could be settled

On an `AA6023A` cartridge with at least 1 MiB PRG-ROM, set bit 4 and read a bank number from `$8000` and from `$C000` for each value of the CHR bank bits. Repeat with bits 3 to 0 set one at a time.

## Current implementation choice

The register is ignored: a write to `+5` changes nothing (`crates/top-cart/src/nes/tier2/aa6023.rs:147-152`). The known part, bit 4, is not modelled.
