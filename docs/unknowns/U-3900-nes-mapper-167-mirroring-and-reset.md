---
system: nes
component: "Subor educational computer cartridge, mapper `167`"
question: "Does bit `0` of `$8000–$9FFF` control nametable mirroring on mapper `167`, and do registers clear or survive on soft console reset?"
impact: low
impact_note: "following `NESdev` for mirroring bit `0` lets games switch H/V mirroring dynamically; PRG banking matches both references"
filed_from: "[Mapper 167 board specification](../../crates/top-cart/src/nes/tier2/mapper167.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3900 — Mirroring bit and reset behaviour on mapper 167

## Question

1. Does bit `0` of `$8000–$9FFF` select Horizontal (`0`) vs Vertical (`1`)
   nametable mirroring on all mapper `167` PCBs?
2. Are the four registers cleared to `0` on a console reset, or do they retain
   their values?

## Why it matters

`nes20db.xml` lists both `H` and `V` header mirroring values across mapper
`167` cartridges; ignoring bit `0` would leave a game stuck in one arrangement
if it toggles mirroring at run time.

## What the references say

- [iNES Mapper 167](https://www.nesdev.org/wiki/INES_Mapper_167): documents
  `$8000–$9FFF` bit `0` (`N`) as `0 = Horizontal`, `1 = Vertical`. Does not
  specify soft-reset behaviour. `single-source`.
- `Mesen2` (`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`,
  `Core/NES/Mappers/Unlicensed/Subor166.h:29`): masks `$8000–$9FFF` with
  `0x10` and ignores bit `0`.

## How it could be settled

Toggle `$8000` bit `0` and trigger a console reset on real Subor mapper `167`
hardware while observing `CIRAM A10` and PRG bank outputs.

## Current implementation choice

TopEmu follows the `NESdev` wiki for mirroring bit `0` (starting at `0` =
Horizontal) and retains registers on soft reset (`TopEmu policy`).
