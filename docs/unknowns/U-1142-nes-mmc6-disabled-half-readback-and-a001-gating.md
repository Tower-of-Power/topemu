---
system: nes
component: "MMC6 (`HKROM`)"
question: "Does reading a disabled 512-byte half return `$00` when the other half is enabled and open bus when both are disabled, and does `$8000.5 = 0` clear `$A001`?"
impact: medium
impact_note: "*StarTropics* I/II RAM-protection probes"
filed_from: "NES tier-1 and tier-2 board research (#513)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1142 — MMC6 disabled-half readback and $8000 bit-5 RAM-enable gating

- System — `nes`
- Impact — medium
- Source keys and contract — NES / Famicom cartridge images, board contract and tier-1 boards (`crates/top-cart/src/nes/mod.rs`), S-NES-BOARD #513, M-NES epic #353

## Question

On Nintendo `MMC6` (`HVC-HKROM`, Mapper 4 submapper 1), when `$8000` bit 5 is set and exactly one of the two 512-byte halves of the 1 KiB internal RAM (`$7000–$71FF` vs `$7200–$73FF`, mirrored across `$7000–$7FFF`) is read-enabled, does reading the disabled half drive `$00` onto the CPU data bus while both-disabled floats open bus, and does clearing `$8000` bit 5 clear the latched `$A001` protection bits or merely ignore writes to `$A001` while gating access?

## Why it matters

*StarTropics* and *Zoda's Revenge: StarTropics II* use `MMC6`'s independent half-bank protection at `$7000–$73FF`; readback probes and save-protection checks observe the difference between `$00` and CPU open bus.

## What the references say

ares (`f14ca405`: `ares/fc/cartridge/board/hvc-hkrom.cpp:44-53,70-76,79-87,104-110`) returns open bus when `$8000.5 == 0` or when both halves are read-disabled, drives `$00` when the addressed half is read-disabled while the other half is read-enabled, clears all four `$A001` read/write bits when `$8000.5` is cleared, and ignores `$A001` writes while `$8000.5 == 0`. Mesen2 (`b9fa69dd`: `Core/NES/Mappers/Nintendo/MMC3.h:142-156,229-232`) unmaps any read-disabled half so that it always returns open bus (never `$00`), and retains `_state.RegA001` across `$8000.5 == 0` writes while still accepting `$A001` writes when `$8000.5 == 0`.

## How it could be settled

A direct read/write probe executed on an `NES-HKROM` (`MMC6B`) board toggling `$8000.5` and every combination of `$A001` bits 7..4 while reading `$7000` and `$7200` with known open-bus bytes.

## Current implementation choice

Adopt Mesen2's baseline (`b9fa69dd`) for the unmapped open-bus path by default, while keeping the board contract capable of driving `$00` on single-half disable and clearing `$A001` on `$8000.5 = 0` once confirmed on `HKROM` silicon.
