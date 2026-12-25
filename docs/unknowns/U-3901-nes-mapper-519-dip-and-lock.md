---
system: nes
component: "`UNL-EH8813A` multicart board, mapper `519`"
question: "What are the DIP switch default, lock behaviour on inner CHR bits, and bank/mirroring widths on real `UNL-EH8813A` cartridges?"
impact: low
impact_note: "following `NESdev` supports all 256 KiB dumps in `nes20db.xml` and dynamic mirroring; DIP switches default to 0"
filed_from: "[Mapper 519 board specification](../../crates/top-cart/src/nes/tier2/mapper519.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3901 — DIP switches, lock mask, and bank widths on mapper 519 (`UNL-EH8813A`)

## Question

1. When address bit `8` (`$0100`) is set on a write, are inner CHR bits `1..0`
   still latched or is the entire write suppressed?
2. Which PRG/CHR width and mirroring bit are wired on `UNL-EH8813A` hardware?
3. What DIP switch configuration (`0..=15`) does each release expect when
   address bit `6` (`$0040`) enables DIP-switch reads?

## Why it matters

`Mesen2` ignores writes when `$0100` is set, masks PRG to 3 bits (128 KiB),
masks CHR to 4 bits (128 KiB), and omits mirroring control — whereas
`nes20db.xml` contains 256 KiB PRG dumps on mapper `519`.

## What the references say

- [NES 2.0 Mapper 519](https://www.nesdev.org/wiki/NES_2.0_Mapper_519):
  specifies 6-bit PRG, 7-bit CHR (bits `1..0` unlocked), data bit `7`
  mirroring (`0 = Vertical`, `1 = Horizontal`), and 4-bit DIP override on
  reads of `$8000–$FFFF`. `single-source`.
- `Mesen2` (`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`,
  `Core/NES/Mappers/Unlicensed/Eh8813A.h:33-55`): ignores entire write when
  `addr & $0100 != 0`, masks PRG with `$07` and CHR with `$0F`, keeps
  `Vertical` mirroring fixed, and clears all state on reset.

## How it could be settled

Probe a real `UNL-EH8813A` cartridge with a write having `A8 = 1` and varying
`D1..D0`, `D7`, and `A5..A0`.

## Current implementation choice

TopEmu follows the `NESdev` wiki for lock scope, bank widths, and mirroring,
clears all fields on reset, and fixes the 4-bit DIP switch value to `0`.
