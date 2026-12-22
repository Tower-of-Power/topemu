---
system: gb
component: "MBC7 accelerometer & EEPROM"
question: "On MBC7 boards, does ROM bank `$00` map bank `0` or `1`, what do `$Ax8x` bits `5..2` read, how does `HALT` within 1.2 ms affect latch, and should `.sav` be LE16 or BE16?"
impact: medium
impact_note: "Affects *Kirby Tilt 'n' Tumble*, *Korokoro Kirby*, and *Command Master* save portability."
filed_from: "[Game Boy cartridge](../../crates/top-core/src/gb/cart/mod.rs) and [cartridge resolver](../../crates/top-cart/src/gb/mod.rs) specifications (issue #762) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2057 — MBC7 ROM bank 0, `$Ax8x` unused bits, 1.2 ms `PHI` noise and `.sav` word endianness

- System — `gb`
- Impact — medium
- Source keys and contract — MBC7 specification (`crates/top-core/src/gb/cart/mbc7.rs`) and `crates/top-cart/src/gb/mod.rs`, R-CART #762, M-GB epic #742

## Question

On physical MBC7 boards (`DMG-A40-01` and `DMG-A47-01`): (1) does writing `$00` to `$2000–$3FFF` map ROM bank `0` or bank `1`, (2) what do unused bits `5..2` of `$Ax8x` read back as, (3) how does stopping `PHI` (via `HALT`) within 1.2 ms of an accelerometer `$AA` latch corrupt X/Y readings, and (4) should raw `.sav` interoperability for 16-bit Microwire EEPROM words standardize on little-endian (SameBoy) or big-endian (mGBA)?

## Why it matters

Affects *Kirby Tilt 'n' Tumble*, *Korokoro Kirby*, and *Command Master* save portability between emulators and hardware-exact register behavior.

## What the references say

Pan Docs (`src/MBC7.md:17-18,39-43`) marks ROM bank 0 mapping as unconfirmed and documents the 1.2 ms `PHI` noise window. SameBoy (`Core/mbc.c:102-104`, `Core/memory.c:366-367,1166,1214`) maps bank 0 directly (`0 -> 0`), reads `$Ax8x` bits `5..2` as `0`, supports only 256 B EEPROM, and stores 16-bit EEPROM words **little-endian** (`LE16`). mGBA (`src/gb/mbc/mbc.c:352,526-527`) maps bank 0 directly, echoes written bits `5..2`, and stores 16-bit EEPROM words **big-endian** (`BE16`). ares (`board/mbc7.cpp:62,150-153`, `mia/medium/game-boy.cpp:283-294`) maps `0 -> 1`, reads bits `5..2` as `1`, and supports both 256 B (`93LC56`) and 512 B (`93LC66`, *Command Master*).

## How it could be settled

Test ROMs on physical *Kirby Tilt 'n' Tumble* and *Command Master* cartridges reading `$4000` after `$2000 = $00`, reading `$A080`, and measuring `HALT` during the 1.2 ms window. For `.sav` endianness, confirm ecosystem interop with flashcart / SameBoy / mGBA saves.

## Current implementation choice

Support both 256 B (`93LC56`) and 512 B (`93LC66`) EEPROM capacities; follow SameBoy for ROM bank `0 -> 0`, `$Ax8x` bits `5..2 = 0`, and default raw `.sav` `LE16` word order (with explicit endian-tagged native container and BE16 import/export option).
