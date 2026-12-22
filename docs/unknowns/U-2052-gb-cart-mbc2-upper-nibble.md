---
system: gb
component: "MBC2 RAM"
question: "On physical `MBC2`/`MBC2A` silicon, do undriven `D7..D4` lines during 512 × 4-bit RAM reads pull up to `$F` immediately or retain the prior bus nibble?"
impact: low
impact_note: "Software omitting `and $0F` or probing floating upper bits depends on `D7..D4`."
filed_from: "[Game Boy cartridge](../../crates/top-core/src/gb/cart/mod.rs) and [cartridge resolver](../../crates/top-cart/src/gb/mod.rs) specifications (issue #762) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2052 — MBC2 built-in RAM upper-nibble (`D7..D4`) electrical behaviour

- System — `gb`
- Impact — low
- Source keys and contract — MBC2 specification (`crates/top-core/src/gb/cart/mbc2.rs`), R-CART #762, M-GB epic #742

## Question

When reading enabled 512 × 4-bit internal RAM on real `MBC2`/`MBC2A` silicon, do the undriven upper data lines (`D7..D4`) always pull up to `$F` immediately, or can they retain the upper nibble of the preceding external-bus transaction before decaying?

## Why it matters

Software that omits `and $0F` after reading MBC2 RAM (or hardware tests checking floating upper bits) depends on whether `D7..D4` reads constant `$F` or exhibits open-bus decay.

## What the references say

`gb-ctr` (`chapter/cartridges/mbc2.typ:106-107`, consensus) states that `D7..D4` are not driven by the MBC2 chip and return the undriven external bus value, which is usually `1` (`$F`). Pan Docs (`src/MBC2.md:19-20`) marks the upper 4 bits as undefined. SameBoy (`Core/memory.c:453-455`), mGBA (`src/gb/mbc/mbc.c:164`) and ares (`ares/gb/cartridge/board/mbc2.cpp:30-31`) all return `0xF0 | (cell & 0x0F)` (consensus for emulation).

## How it could be settled

A test ROM on a physical `DMG-MBC2` / `MBC2A` cartridge reading `$A000` immediately after driving `D7..D4 = 0` on the external bus (e.g. fetching a `$00` opcode from ROM) across DMG and CGB consoles.

## Current implementation choice

Return `0xF0 | (cell & 0x0F)` on enabled MBC2 RAM reads (consensus across SameBoy, mGBA and ares).
