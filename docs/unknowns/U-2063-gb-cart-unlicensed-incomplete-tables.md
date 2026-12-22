---
system: gb
component: "Unlicensed mappers"
question: "What are the unconfirmed BBD/Sintax permutation modes, register protocols of out-of-scope bootleg boards, and the exact `A15` transition count unlocking Sachen MMC2?"
impact: low
impact_note: "Affects obscure unlicensed/bootleg cartridges and Sachen MMC2 boot-ROM compatibility."
filed_from: "[Game Boy cartridge](../../crates/top-core/src/gb/cart/mod.rs) and [cartridge resolver](../../crates/top-cart/src/gb/mod.rs) specifications (issue #762) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2063 — Unlicensed mapper gaps: BBD/Sintax unconfirmed modes, out-of-scope bootlegs and Sachen MMC2 unlock

- System — `gb`
- Impact — low
- Source keys and contract — Unlicensed mappers specification (`crates/top-core/src/gb/cart/unlicensed.rs`), R-CART #762, M-GB epic #742

## Question

What are: (1) the unconfirmed bit-permutation modes for BBD (data modes `1, 2, 3, 6`; bank modes `1, 2, 4, 6, 7`) and Sintax (modes `2, 3, 4, 6, 8, A, C, E`), (2) the hardware register protocols of currently out-of-scope bootleg boards (`Rocket`, `GGB81`, `PKJD`, `VF001`, `Liebao`, `Yong`, `Chong`, `SLMulti`, `Lasama`, `SM3SP`, `GBCK003`, `NewGBCHK`) and unverified flashcarts (`EMS`, `Bung`), and (3) the exact `A15`/address transition count that unlocks Sachen MMC2 across CGB and AGB boot ROMs?

## Why it matters

Affects obscure unlicensed/bootleg cartridges in the `gameboy`/`gbcolor` software lists and exact boot-ROM compatibility for Sachen MMC2 multi-carts.

## What the references say

mGBA (`src/gb/mbc/unlicensed.c:260-320,460-540`, `src/gb/mbc.c:124-138`, single-source) marks the listed BBD and Sintax modes as unknown/unconfirmed, leaves `ROCK`, `LBMC`, `LIBA`, `VF01`, and `SKL8` unimplemented (`AUTODETECT`), and uses a `$31`-read counter for Sachen MMC2. Pan Docs (`src/othermbc.md:14-18`) flags EMS as unverified on real hardware. SameBoy and ares implement none of these boards; Gambatte implements only Sachen MMC1 (`cartridge.cpp:190-444`).

## How it could be settled

Dumping and reverse-engineering physical PCBs / GALs for each bootleg board, sweeping all BBD/Sintax mode values on real cartridges, and capturing `A15` and `A7` on a physical Sachen MMC2 cart during DMG, CGB and AGB boot sequences.

## Current implementation choice

Implement the documented Tier 2 unlicensed mappers (`Wisdom Tree`, `M161`, `Sachen MMC1/MMC2`, `Li Cheng`, `BBD`, `Hitek`, `NT Old 1/2`, `NT New`, `Sintax`) using the confirmed permutation tables (identity fallback + warning on unconfirmed modes), and tag out-of-scope bootleg boards as `UNL_UNSUPPORTED:<kind>` in `fact_table.tsv` so the resolver reports a clear diagnostic.

## CART2 implementation findings

The R-CART headers enumerate mode numbers but omit even the confirmed BBD
non-identity permutations, all Hitek permutations, and Sintax's non-identity
bank permutations. They also omit the NT Old bit permutation and the
encoding of the bank-count and SRAM control fields in register `$5002`.
The resolver marks these boards with `incomplete_mapper_spec`. Their
registers are retained, and the core uses identity transformations and the
physical ROM aperture until the tables and decode are specified. The
secondary-logo CRC values and complete fixed-dump guards are absent, so those
boards rely on catalogue hashes, GBX where available, or explicit overrides.
These limits affect gameplay on images with active protection.
