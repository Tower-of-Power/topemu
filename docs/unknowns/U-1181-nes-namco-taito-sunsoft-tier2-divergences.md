---
system: nes
component: "Tier-2 NES boards (`28`, `68`, `80`/`207`, `93`, `118`, `184`, `210`)"
question: "What is hardware truth for `Namco 340` mirroring `2`/`3`, `Namco 175` `$C000.0`, `Sunsoft-4` NTB timer, `X1-005` `& $FE`, `Sunsoft-1` `H|4`, `Sunsoft-2` bus conflicts, `Action 53` power-on, and `TxSROM` `$8000.7`?"
impact: low
impact_note: "bounded per-board reference divergences and startup corners"
filed_from: "NES tier-1 and tier-2 board research (#805)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1181 — Tier-2 board mirroring, banking, timer, bus-conflict, and power-on divergences

- System — `nes`
- Impact — low
- Source keys and contract — NES / Famicom tier-2 cartridge boards (`crates/top-cart/src/nes/tier2.rs`), S-NES-BOARD2 #805, M-NES epic #353

## Question

Across the remaining tier-2 boards, what is the confirmed hardware truth for six groups of reference divergences (eight questions): (1) `Namco 340` (`210.2`) `$E000` bits `7..6` mirroring codes `2` and `3` (`1B`/`H` in ares/NESdev vs `H`/`1B` in Mesen2) and `Namco 175` (`210.1`) `$C000.0 = 0` (`ReadOnly` vs `OpenBus`), (2) `Sunsoft-4` (`68.1`) *Nantettatte!! Baseball* external-ROM RC timer exact duration (`~107,520` M2 cycles) and `$6000–$7FFF` reload gating when `ramEnable == 1`, (3) `Taito X1-005` (`80`/`207`) `$7EF0`/`$7EF1` bit-0 ignoring (`& $FE`), (4) `Sunsoft-1` (`184`) upper 4 KiB CHR forced bit `2` (`| 4` vs Mesen2's `| $80` typo), (5) `Sunsoft-2` (`93`) bus conflicts and bit-0 CHR-RAM disable, and (6) `Action 53` (`28`) cold power-on outer bank (`$FF` vs `0`) and `TxSROM` (`118`) live `$8000.7` `CIRAM A10` switch?

## Why it matters

Each case reflects either an explicit bug in one reference emulator or an unmeasured analog/startup edge; pinning the contract avoids regressions in *Splatterhouse* (`210.2`), *Nantettatte!! Baseball* (`68.1`), *Wing of Madoola* (`184`), *Fantasy Zone* (`93`), and `Holy Mapperel` (`28`, `118`).

## What the references say

Mesen2 (`b9fa69dd`: `Namco163.h:47,254-259`, `Sunsoft4.h:98-103`, `TaitoX1005.h:51-61`, `Sunsoft184.h:22`, `Sunsoft93.h:16-23`, `Action53.h:17-24`, `TxSRom.h:15-37`) maps `Namco 340` `2=H, 3=1B`, `Namco 175` `$C000.0=0 -> ReadOnly`, `Sunsoft-4` timer reload on any `$6000–$7FFF` write (`1024*105` M2), `X1-005` `value`/`value+1`, `Sunsoft-1` `0x80 | ((val >> 4) & 7)`, `Sunsoft-2` CHR-RAM enable bit 0 with no bus conflicts, `Action 53` `_regs = 0` + `SelectPrgPage(1, -1)`, and `TxSROM` nametable update only on `$8001`. ares (`f14ca405`: `namco-340.cpp:31-35,74-79`, `sunsoft-4.cpp:59-64`, `taito-x1-005.cpp:54,69-70`, `sunsoft-1.cpp:31,59`, `sunsoft-2.cpp:40-46`, `action53.cpp:96`, `hvc-txrom.cpp:167-180`) maps `Namco 340` `2=1B, 3=H`, `Namco 175` `$C000.0=0 -> OpenBus`, `Sunsoft-4` timer reload only when `!ramEnable`, `X1-005` `data >> 1 << 11`, `Sunsoft-1` `data.bit(4,5) | 4`, `Sunsoft-2` no bit-0 CHR gate and no bus conflicts, `Action 53` `programOuterBank = 0xFF`, and `TxSROM` live `characterMode` evaluation. NESdev corroborates ares on `Namco 340`, `X1-005`, `Sunsoft-1`, `Action 53`, and `TxSROM`, and documents bus conflicts on `Sunsoft-2`.

## How it could be settled

Targeted hardware probes on `NAMCO-340`, `NAMCO-175`, `SUNSOFT-4` (`NTB-SUB-PCB`), `TAITO-X1-005`, `SUNSOFT-1`, `SUNSOFT-2`, `Action 53` CPLD, and `HVC-TKSROM` cartridges.

## Current implementation choice

Follow corroborated hardware wiring where two independent sources agree (`Namco 340` `0=1A, 1=V, 2=1B, 3=H`; `X1-005` `& $FE`; `Sunsoft-1` `((val >> 4) & 3) | 4`; `Action 53` power-on `regs[3] = $FF`; `TxSROM` live `$8000.7` `CIRAM A10`), and follow Mesen2's baseline on `Namco 175` `$C000.0=0` (`ReadOnly`), `Sunsoft-4` `107,520`-M2 timer reload on `$6000–$7FFF` writes, and `Sunsoft-2` bit-0 CHR-RAM gating (with bus conflicts enabled per hardware PCB wiring).
