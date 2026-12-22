---
system: nes
component: "Discrete boards (`UxROM`/`CNROM`/`AxROM`/`Color Dreams`/`BNROM`/`GxROM`)"
question: "What is the analog pull-down contention behaviour across ROM types, and should submapper 0 default to conflict-free or AND-conflict semantics without a hash override?"
impact: medium
impact_note: "bus-conflict-sensitive titles vs legacy iNES 1.0 ROMs"
filed_from: "NES tier-1 and tier-2 board research (#513)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1143 — Discrete-board bus conflicts default (submapper 0) and analog pull-down dominance

- System — `nes`
- Impact — medium
- Source keys and contract — NES / Famicom cartridge images, board contract and tier-1 boards (`crates/top-cart/src/nes/mod.rs`), S-NES-BOARD #513, M-NES epic #353

## Question

For legacy iNES 1.0 and NES 2.0 submapper 0 images on discrete-logic mappers (`UxROM` #2, `CNROM` #3, `AxROM` #7, `Color Dreams` #11, `BNROM` #34, `GxROM` #66), what is the real-hardware analog contention result across mask-ROM vs EPROM vs flash parts (pure bitwise AND vs ROM-bit dominance), and should submapper 0 default to conflict-free or AND-conflict semantics when no verified hash correction applies?

## Why it matters

Some commercial titles (e.g., *Cybernoid* on `CNROM`) rely on bus conflicts to function, whereas certain unlicensed ports, prototypes, and legacy homebrew ROMs stamped with submapper 0 write bank values without matching ROM tables and break if conflicts are forced.

## What the references say

Mesen2 (`b9fa69dd`: `Core/NES/Mappers/Nintendo/UNROM.h:20`, `CNROM.h:17`, `AXROM.h:18`, `GxRom.h:1-22`, `Core/NES/Mappers/Unlicensed/ColorDreams.h:10`, `Core/NES/Mappers/Irem/BnRom.h:10`, `Core/NES/BaseMapper.cpp:887-893`) models bus conflicts as bitwise AND (`written & rom_byte`), defaults submapper 0 to **no** bus conflicts on `UxROM`, `CNROM`, `AxROM`, and `GxROM` (enabling conflicts only on submapper 2 or via `GameDatabase`), while enabling conflicts by default on `Color Dreams` and `BNROM`. ares (`f14ca405`: `ares/fc/cartridge/board/hvc-cnrom.cpp:47`, `hvc-uxrom.cpp`, `hvc-axrom.cpp`, `hvc-gxrom.cpp`, `colordreams-74x377.cpp`, `hvc-bnrom.cpp`) models AND conflicts on `CNROM` only and omits them on the other five discrete boards. NESdev documentation confirms that stock commercial discrete boards exhibit NMOS/TTL low-dominant (bitwise AND) conflicts unless built with extra `/OE` gating (NES 2.0 submapper 1).

## How it could be settled

Oscilloscope measurements across mask-ROM and EPROM discrete PCBs for contention edge cases, combined with verified hash-table entries for legacy iNES 1.0 titles whose headers omit submapper 1 vs 2.

## Current implementation choice

Follow NES 2.0 submappers explicitly (`submapper 1` = no conflicts, `submapper 2` = bitwise AND conflicts) and follow Mesen2 (`b9fa69dd`) for `submapper 0` (`inferred` provenance: no conflicts on #2/#3/#7/#66 unless overridden by verified hash entry; bitwise AND conflicts on #11 and #34 `BNROM`), recording the resolved bus-conflict boolean in machine identity.
