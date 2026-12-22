---
system: gb
component: "HuC1 mapper & IR"
question: "On `HuC1`/`HuC1A`, does ROM bank `$00` map bank `0` or `1`, how many RAM bank bits exist (`2` vs `3`), and does HuC1 IR timing differ from CGB `RP`?"
impact: low
impact_note: "Affects HuC1 homebrew, *Pokémon Card GB* / *Bomberman Quest* IR transfers, and bank-0 tests."
filed_from: "[Game Boy cartridge](../../crates/top-core/src/gb/cart/mod.rs) and [cartridge resolver](../../crates/top-cart/src/gb/mod.rs) specifications (issue #762) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2059 — HuC1 ROM bank 0 mapping, RAM bank width and IR receiver timing

- System — `gb`
- Impact — low
- Source keys and contract — HuC1/HuC3 specification (`crates/top-core/src/gb/cart/huc.rs`), R-CART #762, M-GB epic #742

## Question

On physical Hudson Soft `HuC1`/`HuC1A` silicon: (1) does writing `$00` to `$2000–$3FFF` map ROM bank `0` or bank `1` at `$4000–$7FFF`, (2) how many RAM bank bits are implemented at `$4000–$5FFF` (`2` bits for 32 KiB vs `3` bits), and (3) do HuC1 IR receiver warmup and ambient-adaptation timings differ from the CGB `RP` (`$FF56`) IR receiver?

## Why it matters

Affects HuC1 homebrew, *Pokémon Card GB* / *Bomberman Quest* IR transfers, and bank-0 edge tests on HuC1 cartridges.

## What the references say

Pan Docs (`src/HuC1.md:27-35`, single-source via `jrra.zone`) notes at least 6 ROM bank bits and at least 2 RAM bank bits without confirming bank `0` translation. SameBoy (`Core/mbc.c:126-129`, `Core/gb.h:427-431`, `Core/timing.c:130-191`) maps bank `0` directly (`0 -> 0`), stores 3 bits for `huc1.bank_high`, and shares the CGB `RP` IR warmup/decay filter (with a comment noting the shared filter is inaccurate when both CGB and HuC1/3 IR are active). mGBA (`src/gb/mbc/licensed.c:57-84`) maps bank `0` directly. ares (`ares/gb/cartridge/board/huc1.cpp:41`) translates `0 -> 1`.

## How it could be settled

Probe a physical `HuC1` / `HuC1A` cartridge by writing `$00` to `$2000`, testing `$4000` bits `2..0` on a board with ≥ 64 KiB RAM, and measuring IR photodiode pulse/hold timing with a modulated IR source.

## Current implementation choice

Follow SameBoy: allow ROM bank `0` directly (`0 -> 0`), mask RAM bank to the fitted SRAM size (up to 3 bits stored), and use a deterministic IR warmup/decay model decoupled from CGB `RP` state.
