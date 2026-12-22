---
system: gb
component: "MMM01 unmapped mode"
question: "While MMM01 is unlocked (`MAP_LOCK == 0`), is SRAM reachable, does `ROM_BANK_LOW` bit 0 affect `$4000–$7FFF`, and does a simultaneous mask+lock write latch the new mask first?"
impact: low
impact_note: "Menu firmware or homebrew probing MMM01 before locking into a sub-game."
filed_from: "[Game Boy cartridge](../../crates/top-core/src/gb/cart/mod.rs) and [cartridge resolver](../../crates/top-cart/src/gb/mod.rs) specifications (issue #762) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2062 — MMM01 unmapped-mode RAM access, `$4000–$7FFF` LSB and simultaneous mask+lock write

- System — `gb`
- Impact — low
- Source keys and contract — MMM01 specification (`crates/top-core/src/gb/cart/mmm01.rs`), R-CART #762, M-GB epic #742

## Question

On physical `DMG-MMM01` silicon while in unmapped (`MAP_LOCK == 0`) mode: (1) is external SRAM at `$A000–$BFFF` accessible before locking, (2) does bit 0 of `ROM_BANK_LOW` (after anti-masked `0 -> 1`) affect the bank mapped at `$4000–$7FFF` while unmapped, and (3) does a single write to `$0000–$1FFF` that sets both `MAP_LOCK` (bit 6) and `RAM_BANK_MASK` (bits 5..4) latch the new mask before locking?

## Why it matters

Menu firmware or homebrew targeting MMM01 that accesses SRAM prior to locking or sets `RAM_BANK_MASK` and `MAP_LOCK` in a single write could behave differently on real MMM01 silicon.

## What the references say

Pan Docs (`src/MMM01.md:78-85,103,157-160`, single-source via Tauwasser) explicitly marks all three behaviors as unverified on hardware, noting that *Momotarou Collection 2* (the sole commercial MMM01 cart with RAM) writes `RAM_BANK_MASK` twice before setting `MAP_LOCK`. SameBoy (`Core/mbc.c:105-125`, `Core/memory.c:888-900`) maps fixed `-2`/`-1` while unmapped and latches `ram_bank_mask` on the same write that sets `locked`, while also containing bugs in mode-0 RAM masking and reset mask initialization. mGBA (`licensed.c:10-55`) and ares (`board/mmm01.cpp`) omit bank masks and multiplex mode altogether.

## How it could be settled

Test routines executed via a cartridge flasher / bus harness on a physical `DMG-MC-SFCN-01` (*Momotarou Collection 2*) MMM01 cartridge probing SRAM in unmapped mode, `$4000` reads after writing `$2000` while unmapped, and single-write mask+lock transitions.

## Current implementation choice

Follow Pan Docs / SameBoy for the lock write (latch `RAM_BANK_MASK` simultaneously when `MAP_LOCK` transitions `0 -> 1`), map fixed `(last-1, last)` banks while unmapped, and allow SRAM access when `RAM_ENABLE == $xA` per the full 7-bit Pan Docs formulas.

## CART2 implementation findings

The core applies the unmapped menu bank pair consistently, keeps SRAM gated
until lock, and latches the RAM mask on the write that asserts the lock
bit. These choices cover the documented menu initialization sequence and
await an unmapped-mode hardware trace.
