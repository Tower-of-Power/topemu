---
system: nes
component: "MMC1 / SxROM"
question: "Does bit-7 reset bypass the consecutive-cycle write filter across MMC1 revisions, how do `SNROM`/`SOROM`/`SUROM`/`SXROM` mux `CHR A14–A16` in 4 KiB mode, and does disabled PRG-RAM return open bus or `$00`?"
impact: medium
impact_note: "RMW reset (*Shinsenden*), 512 KiB `SUROM`, `SOROM` saves and `SNROM` RAM disable"
filed_from: "NES tier-1 and tier-2 board research (#513)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1140 — MMC1 consecutive-write reset, SNROM RAM disable, and SUROM/SOROM/SXROM CHR-line muxing

- System — `nes`
- Impact — medium
- Source keys and contract — NES / Famicom cartridge images, board contract and tier-1 boards (`crates/top-cart/src/nes/mod.rs`), S-NES-BOARD #513, M-NES epic #353

## Question

Across Nintendo MMC1 silicon revisions (`MMC1`, `MMC1A`, `MMC1B1/2/3`, `MMC1C`), does a write with bit 7 set (`reset`) bypass the consecutive-cycle write filter on a read-modify-write instruction, how do `SNROM` (`CHR A16` PRG-RAM disable), `SOROM` (which 8 KiB SRAM chip is battery-backed on `CHR A15` = 0 vs 1), and `SUROM`/`SXROM` (`CHR A16`/`A15`/`A14` PRG/WRAM bank selection) behave when 4 KiB CHR mode is active and `$A000` differs from `$C000`, and does disabled PRG-RAM return open bus or `$00`?

## Why it matters

Read-modify-write reset sequences (*Shinsenden*), 512 KiB PRG titles (*Dragon Quest IV* / *Dragon Warrior III–IV* on `SUROM`), 16 KiB split volatile/battery `SOROM` saves (*Romance of the Three Kingdoms*, *Nobunaga's Ambition*), and `SNROM` RAM-disable probes depend on these exact pin-mux and filter details.

## What the references say

Mesen2 (`b9fa69dd`: `Core/NES/Mappers/Nintendo/MMC1.h:121-139,201-210`) bypasses the `< 2` M2-cycle consecutive-write filter whenever bit 7 is set, selects the extra PRG/WRAM high bits from whichever of `$A000` or `$C000` was written most recently when 4 KiB CHR mode is enabled, omits `SNROM`'s CHR bit 4 PRG-RAM disable, maps `SOROM` bit 3 = 0 to battery-backed save RAM and bit 3 = 1 to volatile work RAM, and returns CPU open bus (`BaseMapper.cpp:854-864`) when PRG-RAM is disabled. ares (`f14ca405`: `ares/fc/cartridge/board/hvc-sxrom.cpp:103-113,136-139,152-156,162-169`) blocks all writes during its 2-cycle `writeDelay` (including bit-7 reset), always reads high PRG/WRAM bits from `characterBank[0]`, implements `SNROM` bit-4 disable (returning open bus when bit 4 is set, but `$00` when `$E000.4` disables RAM), and treats all 16 KiB on `SOROM` as one save RAM file. NESdev hardware documentation notes that on real `SUROM`/`SXROM`/`SOROM`/`SNROM` PCBs the high CHR output pins (`CHR A14–A16`) are driven directly by the live PPU `A12` address line in 4 KiB CHR mode, meaning CPU reads would observe the bank corresponding to whatever pattern table the PPU is currently addressing unless `$A000` and `$C000` agree.

## How it could be settled

Bench capture on identified `MMC1A`, `MMC1B2`, `SNROM`, `SOROM`, and `SUROM` cartridges testing RMW `INC`/`DEC` with bit 7 set, reading `$6000–$7FFF` with `$E000.4 = 1` and with `SNROM` bit 4 toggled, verifying which `SOROM` bank survives power-off, and reading PRG/WRAM while `$A000 != $C000` in 4 KiB CHR mode.

## Current implementation choice

Follow Mesen2 (`b9fa69dd`) as the baseline contract: allow bit-7 reset on consecutive cycles, use the last-written CHR bank register in 4 KiB CHR mode for `SUROM`/`SXROM`/`SOROM`, map `SOROM` bit 3 = 0 to battery-backed RAM and bit 3 = 1 to volatile work RAM, and return CPU open bus when PRG-RAM is disabled. Record `SNROM` bit-4 RAM disable as an open hardware check.
