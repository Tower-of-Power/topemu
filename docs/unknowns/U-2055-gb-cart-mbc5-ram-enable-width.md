---
system: gb
component: "MBC5 RAM enable"
question: "Do all physical MBC5 silicon revisions compare all 8 data bits (`value == $0A`) for `$0000–$1FFF` RAM enable, or do some compare only the low nibble?"
impact: low
impact_note: "Homebrew or test ROMs writing `$1A`/`$FA` to enable MBC5 SRAM."
filed_from: "[Game Boy cartridge](../../crates/top-core/src/gb/cart/mod.rs) and [cartridge resolver](../../crates/top-cart/src/gb/mod.rs) specifications (issue #762) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2055 — MBC5 `RAMG` (`$0000–$1FFF`) 8-bit vs 4-bit comparison across revisions

- System — `gb`
- Impact — low
- Source keys and contract — MBC5 specification (`crates/top-core/src/gb/cart/mbc5.rs`), R-CART #762, M-GB epic #742

## Question

Do all physical MBC5 silicon revisions compare all 8 data bits (`value == $0A`) for `$0000–$1FFF` RAM enable, or do some revisions compare only the low nibble (`(value & $0F) == $0A`)?

## Why it matters

Homebrew or test ROMs writing `$1A` or `$FA` to `$0000–$1FFF` to enable MBC5 SRAM will succeed under a 4-bit compare and fail under an 8-bit compare.

## What the references say

`gb-ctr` (`chapter/cartridges/mbc5.typ:12-30`, hw-measured) explicitly states that MBC5 `RAMG` is a full 8-bit register where only `$0A` enables RAM and `$8A`/`$1A` disable it. SameBoy (`Core/memory.c:864`) checks `value == 0x0A`. Conversely, Pan Docs (`src/MBC5.md:27`), Gambatte (`cartridge.cpp:627`) and ares (`board/mbc5.cpp:39`) claim only the lower 4 bits are checked (`(value & $0F) == $0A`), while mGBA (`mbc/mbc.c:214-224`) enables on `$0A`, disables on `$00`, and ignores all other values.

## How it could be settled

Run a test ROM writing `$00..$FF` to `$0000` and testing SRAM R/W across multiple physical MBC5 date codes and rumble/non-rumble PCBs.

## Current implementation choice

Follow SameBoy and `gb-ctr`: enable SRAM if and only if full 8-bit `value == $0A`, and disable on all other values.
