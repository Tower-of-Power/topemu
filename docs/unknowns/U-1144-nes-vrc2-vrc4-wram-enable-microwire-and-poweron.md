---
system: nes
component: "Konami VRC2 / VRC4"
question: "Does `$9002` bit 0 gate `WRAM /CE` on all VRC4 revisions, does the VRC2 1-bit Microwire latch cover `$6000–$6FFF` or `$6000–$7FFF`, and what are power-on register states?"
impact: medium
impact_note: "VRC2 `$6000` probes and VRC4 WRAM protection/boot assumptions"
filed_from: "NES tier-1 and tier-2 board research (#513)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1144 — Konami VRC2/VRC4 $9002 WRAM enable, VRC2 1-bit latch range, and register power-on state

- System — `nes`
- Impact — medium
- Source keys and contract — NES / Famicom cartridge images, board contract and tier-1 boards (`crates/top-cart/src/nes/mod.rs`), S-NES-BOARD #513, M-NES epic #353

## Question

On Konami `VRC4` (Mappers 21, 23, 25), does `$9002`/`$9003` bit 0 gate `WRAM /CE` on all `VRC4` board revisions (and return open bus when cleared), does the `VRC2` 1-bit Microwire latch respond across `$6000–$6FFF` only or `$6000–$7FFF` (and does it drive bit 0 cleanly over open bus bits 7..1), and what are the hardware power-on values of `VRC2`/`VRC4` banking and mirroring registers?

## Why it matters

`VRC2` titles lacking WRAM probe the `$6000` latch (e.g., *Wai Wai World*), `VRC4` titles with WRAM write `$9002` to configure PRG swap mode and WRAM enable, and `VRC4` submapper `23.1` (`VRC4f`) vs `23.2` (`VRC4e`) vs `23.3` (`VRC2b`) differ in whether IRQ and WRAM control exist.

## What the references say

NESdev hardware documentation specifies that `VRC4` `$9002` bit 0 enables `WRAM /CE` (pin 19), that `VRC2` without WRAM exposes a 1-bit Microwire latch at `$6000–$6FFF` driving bit 0 while leaving bits 7..1 open bus, and that Mapper 23 submapper 1 is `VRC4f` (`A0=CPU A0`, `A1=CPU A1`). Mesen2 (`b9fa69dd`: `Core/NES/Mappers/Konami/VRC2_4.h:54-59,105-108,145-157,180-190`) omits `$9002` bit-0 WRAM gating, registers the `VRC2` latch across `$6000–$7FFF` (returning `_latch | (open_bus & 0xFE)`), omits an explicit `case 1` for `23.1` (`VRC4f`, falling through to `VRC2b`), and uses `GetPowerOnByte()` for bank latches. ares (`f14ca405`: `ares/fc/cartridge/board/konami-vrc2.cpp:34-41,57-60`, `konami-vrc4.cpp:54-60,83-107`, `mia/medium/famicom.cpp:347-351`) omits `$9002` bit-0 WRAM gating, restricts the `VRC2` latch to `$6000–$6FFF` (combining via `open_bus | latch` rather than clearing bit 0 first), maps `23.1` to board `KONAMI-VRC-4` with chip `type=VRC2`, limits CHR registers to 8 bits (256 KiB vs Mesen2's 9-bit 512 KiB), and zero-initializes registers.

## How it could be settled

Hardware probes on `VRC2b` (`350603`/`351179`), `VRC4a` (`352398`), `VRC4b` (`351406`), and `VRC4e` (`352396`) cartridges reading `$6000–$7FFF` with bit 0 of `$9002` cleared and set, and testing `$7000–$7FFF` vs `$6000–$6FFF` on a WRAM-less `VRC2` board.

## Current implementation choice

Follow NES 2.0 submapper assignments including explicit `23.1` (`VRC4f`, `A0=CPU A0`, `A1=CPU A1`) with 9-bit CHR banking (matching Mesen2 `VRC2_4.h:124`), restrict the WRAM-less `VRC2` 1-bit latch to `$6000–$6FFF` with `(open_bus & 0xFE) | latch`, and keep `VRC4` WRAM enabled by default unless `$9002` bit-0 gating is explicitly validated against retail VRC4 titles.
