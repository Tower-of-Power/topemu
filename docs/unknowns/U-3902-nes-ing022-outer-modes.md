---
system: nes
component: "`TEC9719`/`ING003C`/`ING-022` `MMC3` multicarts, mappers `126`, `422`, and `534`"
question: "How do `$6000` bit `5` (`b`) inversion, `$6001` `SL0`/single-screen control, `$6003` modes `8..=F`, and mapper `422` submappers `2..=4` behave on hardware?"
impact: low
impact_note: "standard `MMC3`, `NROM-128`/`256`, 8 KiB CHR mode, outer bank masks, lockout, and `534` inverted `$C000` latch are implemented"
filed_from: "[ING-022 board specification](../../crates/top-cart/src/nes/tier2/ing022.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3902 — Extended outer-register modes on mappers 126, 422, and 534

## Question

1. On 4 MiB PRG-ROM cartridges, does `$6000` bit `5` (`b`) invert `PRG A21`
   on all three ASICs (`TEC9719`, `ING003C`, `ING-022`)?
2. How do `$6001` bits `0` (`SL0` menu select) and `1` (single-screen
   mirroring), and `$6003` `UNROM`/`ANROM` modes `8..=F`, remap CPU writes and
   PRG outputs?
3. Do `$6000–$6003` gate on `MMC3` `$A001.7` on every PCB revision, or do
   older `TEC9719` boards accept outer writes regardless of `$A001`?
4. What distinguish mapper `422` submappers `2..=4`?

## Why it matters

Multicarts that use `UNROM`/`ANROM` sub-modes, 4 MiB inverted halves, or
solder-pad `SL0` menu selection will need these paths to launch all entries.

## What the references say

- [NES 2.0 Mapper 534](https://www.nesdev.org/wiki/NES_2.0_Mapper_534):
  documents `$6000–$6003`, `$A001.7` write gating, `b` inversion, `SL0`,
  `1-screen` mirroring, modes `0..=F`, and `534`'s inverted `$C000` latch.
  `single-source`.
- `Mesen2` (`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`,
  `Core/NES/Mappers/Mmc3Variants/MMC3_126.h:1-88`): implements `$6000–$6003`
  with modes `0`, `1/2`, `3`, 8 KiB CHR mode, and bit-7 lockout without
  `$A001.7` gating, `b` inversion, or modes `8..=F`.

## How it could be settled

Probe `TEC9719`, `ING003C`, and `ING-022` cartridges across `$6000–$6003`
modes `0..=F` with `$A001` both `$00` and `$80`.

## Current implementation choice

TopEmu implements modes `0`, `1/2`, and `3`, 8 KiB CHR mode, outer bank masks
(with `126` vs `422`/`534` `A18`/`A19` order), bit-7 lockout, `$A001.7` write
gating, reset clearing, and `534`'s inverted `$C000` latch. Submappers `2..=4`
of mapper `422` stay refused.
