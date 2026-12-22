---
system: gb
component: "MBC3 latch & non-RTC"
question: "Does writing a value other than `$00`/`$01` to `$6000–$7FFF` disarm a pending `$00` latch write, and what do `$08–$0C` selects map on non-RTC (`$11–$13`) MBC3 boards?"
impact: low
impact_note: "Test ROMs probing latch edge cases and non-RTC MBC3 carts with stray `$4000–$5FFF` writes."
filed_from: "[Game Boy cartridge](../../crates/top-core/src/gb/cart/mod.rs) and [cartridge resolver](../../crates/top-cart/src/gb/mod.rs) specifications (issue #762) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2053 — MBC3 latch disarming on non-`$00`/`$01` writes and non-RTC `$08–$0C` decode

- System — `gb`
- Impact — low
- Source keys and contract — MBC3/MBC30 specification (`crates/top-core/src/gb/cart/mbc3.rs`), R-CART #762, M-GB epic #742

## Question

On real MBC3/MBC3A/MBC3B/MBC30 silicon: (1) does writing a value other than `$00` or `$01` (such as `$02` or `$FF`) to `$6000–$7FFF` disarm a pending `$00` latch write, and (2) on a non-RTC MBC3 board (`$11–$13`, no 32.768 kHz crystal), do `$4000–$5FFF` writes `$08–$0C` map frozen/unclocked RTC latches, return open bus, or alias SRAM banks `0..3`?

## Why it matters

Test ROMs probing MBC3 latch edge cases and non-RTC MBC3 carts with stray `$4000–$5FFF` writes can observe different behavior between SameBoy and hardware.

## What the references say

Pan Docs (`src/MBC3.md:57-63`) states that `$00` followed by `$01` latches clock data. Gambatte (`rtc.cpp`), mGBA (`mbc/mbc.c:199-207`) and ares (`board/mbc3.cpp:133-143`) require a `0 -> 1` sequence (`last == 0 && data == 1`). SameBoy (`Core/memory.c:854-857`) latches unconditionally on any write to `$6000–$7FFF`, ignoring the written value. For non-RTC MBC3 (`$11–$13`), SameBoy (`Core/memory.c:419,447-452`) bypasses RTC reads and masks `ram_bank &= 3`, whereas physically the same MBC3 die may still contain unclocked RTC flip-flops when the crystal pins are unpopulated.

## How it could be settled

Run a latch-sequence matrix (`$00 -> $02 -> $01`, `$01 -> $01`, `$00 -> $01`) on physical MBC3, MBC3A, MBC3B and MBC30 cartridges, and probe `$4000 = $08..$0C` on a crystal-less `DMG-L*` MBC3 board.

## Current implementation choice

Require `last_latch == $00 && value == $01` (storing `last_latch = value`) on RTC variants; on non-RTC variants treat `$6000–$7FFF` as a no-op and mask `$4000–$5FFF` to SRAM banks (`& 3` on MBC3, `& 7` on MBC30).
