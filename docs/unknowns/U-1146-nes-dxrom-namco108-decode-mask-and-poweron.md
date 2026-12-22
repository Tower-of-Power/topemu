---
system: nes
component: "DxROM / Namco 108 (Mapper 206)"
question: "Do `$A000–$FFFF` writes alias `$8000–$8001` or decode strictly in `$8000–$9FFF` (`$E001`), and what are power-on `R0–R7` states?"
impact: low
impact_note: "Mapper 206 probes and uninitialized-bank boot assumptions"
filed_from: "NES tier-1 and tier-2 board research (#513)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1146 — DxROM / Namco 108 (Mapper 206) register decode mask and power-on state

- System — `nes`
- Impact — low
- Source keys and contract — NES / Famicom cartridge images, board contract and tier-1 boards (`crates/top-cart/src/nes/mod.rs`), S-NES-BOARD #513, M-NES epic #353

## Question

On Namco `108`/`109`/`118`/`119` and Tengen `MIMIC-1` (`DxROM`, Mapper 206), do register writes at `$A000–$FFFF` alias `$8000–$8001` or are register writes decoded strictly in `$8000–$9FFF` (mask `$E001`), and what are the hardware power-on values of `R0–R7`?

## Why it matters

Software or hardware test probes writing to `$A000–$FFFF` on Mapper 206 behave differently under `$8001` mirroring versus `$E001` decoding; additionally, implementing Mapper 206 by inheriting `MMC3` without disabling IRQ state risks spurious IRQs if power-on state is non-zero.

## What the references say

Mesen2 (`b9fa69dd`: `Core/NES/Mappers/Namco/Namco108.h:14-27`) subclasses `MMC3`, folds all `$8000–$FFFF` writes via `addr &= 0x8001`, masks `$8000` writes with `0x3F`, and inherits `MMC3`'s power-on register initialization. ares (`f14ca405`: `ares/fc/cartridge/board/namco-118.cpp:52-70`) decodes strictly `address & 0xE001` (`$8000–$9FFF`), restricts PRG banks `R6`/`R7` to 4 bits and CHR banks `R0–R5` to 6 bits, has no IRQ logic, and zero-initializes registers. NESdev specifies mask `$E001` (`$8000–$9FFF`), 4-bit PRG (`0..15`), 6-bit CHR (`0..63`, `R0`/`R1` ignoring bit 0), and no IRQ or PRG-RAM.

## How it could be settled

A bench test on a `NES-DE1ROM`/`DRROM` (Namco 108/118) and Tengen `MIMIC-1` board writing to `$A000–$FFFF` and verifying whether `R0–R7` change, plus sampling cold power-on bank indices.

## Current implementation choice

Implement Mapper 206 as a dedicated IRQ-free board decoding `$8000–$9FFF` (`addr & 0xE001`) with 4-bit PRG and 6-bit CHR bank widths (consensus between NESdev and ares, avoiding inherited `MMC3` IRQ side effects).
