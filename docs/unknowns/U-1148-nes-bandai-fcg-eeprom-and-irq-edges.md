---
system: nes
component: "Bandai FCG / `LZ93D50` (`16`, `153`, `159`)"
question: "Does `$800D.7` (`OE`) tri-state SDA, how does `X24C01` MSB-first silicon affect `.eeprom128` saves, does IRQ wrap or stop, what is `$6000` open-bus mask, and how does `153` mux `PRG A18`?"
impact: medium
impact_note: "Bandai EEPROM persistence, raster IRQs, and *Famicom Jump II* PRG banking"
filed_from: "NES tier-1 and tier-2 board research (#805)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1148 — Bandai FCG $800D OE gating, X24C01 bit-order save layout, IRQ wrap, open-bus mask, and Mapper 153 PRG A18

- System — `nes`
- Impact — medium
- Source keys and contract — NES / Famicom tier-2 cartridge boards (`crates/top-cart/src/nes/tier2.rs`), S-NES-BOARD2 #805, M-NES epic #353

## Question

On Bandai `LZ93D50` / `FCG-1`/`FCG-2` boards (Mappers `16`, `153`, `159`), (1) does `$800D` bit `7` (`OE`) tri-state host `SDA` independently of bit `6`, (2) does any Mapper `159` title perform multi-byte sequential `X24C01` reads/writes sensitive to MSB-first real silicon vs Mesen2's LSB-first software model (and what `.sav`/`.eeprom128` byte ordering should interoperate), (3) does the 16-bit `M2` IRQ counter wrap and re-trigger every `65,536` cycles or auto-disable upon `0 -> $FFFF` underflow, (4) does reading `$6000–$7FFF` on non-Datach `LZ93D50` boards leave bit `3` open bus (`mask $EF`) or drive bit `3` low (`mask $E7`), and (5) on Mapper `153` (*Famicom Jump II*), is outer `PRG A18` driven by PPU-address-muxed `$8000–$8003` CHR pins or effectively ORed across `$8000–$8007`?

## Why it matters

Bandai's *Dragon Ball Z*, *SD Gundam*, *Magical Taruruuto-kun*, and *Famicom Jump II* titles rely on `X24C01`/`X24C02` EEPROM persistence and `M2` scanline/raster IRQs; bit-order or IRQ-wrap differences change save file portability and mid-screen splits.

## What the references say

NESdev (`Bandai_FCG_board`, `INES_Mapper_016`, `INES_Mapper_153`, `INES_Mapper_159`) and the 1990 Xicor Data Book document `X24C01` as physically MSB-first (`A6..A0, R/W`, `D7..D0`, matching TopEmu `crates/top-cart/src/eeprom.rs:71,78,352,406`), `$800D` bit `7` as read/write direction (`OE`), and Mapper `153` outer `PRG A18` wired to `CHR0–CHR3` (`$8000–$8003`). Mesen2 (`b9fa69dd`: `Core/NES/Mappers/Bandai/BandaiFcg.h:129-171,229-236`, `Eeprom24C01.h:11-26`) ignores `$800D.7`, shifts `X24C01` LSB-first, keeps `_irqEnabled = true` on `0 -> $FFFF` wrap, masks `$6000–$7FFF` open bus with `$E7` (clearing bit 3), and ORs bit 0 of all eight `$8000–$8007` for Mapper `153`. ares (`f14ca405`: `ares/component/eeprom/m24c/m24c.cpp:100-124`, `ares/fc/cartridge/board/bandai-fcg.cpp:15-21`, `bandai-lz93d50.cpp:33-47,52,63-66,82-88`) ignores `$800D.7`, models `X24C01` MSB-first, clears `irqEnable = false` on `--irqCounter == 0xFFFF`, preserves all open-bus bits except bit 4 (`mask $EF`), and ORs bit 0 of `$8000–$8003` only.

## How it could be settled

Logic-analyzer and Kazzo/INLretro probes on retail `BANDAI-FCG-2`, `BANDAI-LZ93D50` (`X24C01` and `X24C02`), and `BANDAI-FCG-3` (*Famicom Jump II*) cartridges testing `$800D.7` with `$800D.6 = 0`, single vs sequential `X24C01` EEPROM reads, IRQ re-firing after `65,536` M2 cycles, `$6000` bit-3 open bus, and writing divergent bits to `$8000–$8007`.

## Current implementation choice

Reuse `crates/top-cart/src/eeprom.rs` (`Part::X24c01` MSB-first and `Part::X24c02` MSB-first) with `scl = bit 5`, `sda = (bit 7 != 0) || (bit 6 != 0)`, `Partial { value: sda << 4, mask: 0x10 }` on `$6000–$7FFF` reads, Mesen2's continuous-wrap `M2` IRQ baseline (`if counter == 0 { irq } counter -= 1`), and Mesen2's `$8000–$8007` bit-0 OR for Mapper `153`.
