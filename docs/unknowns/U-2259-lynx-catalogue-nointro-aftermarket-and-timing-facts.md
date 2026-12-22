---
system: lynx
component: "Cartridge fact table"
question: "Which hashes, EEPROM/ComLynx flags, and runtime Timer 0/2 LCD refresh rates apply to absent No-Intro Aftermarket/Private sets and unmeasured titles?"
impact: medium
impact_note: "aftermarket/private identification and LCD timing; 141 verified rows committed, `unknown` where unmeasured"
filed_from: "[Atari Lynx cartridge hardware](../../crates/top-core/src/lynx/cart.rs) and [cartridge media/catalogue](../../crates/top-cart/src/lynx/mod.rs) specifications (issue #384) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2259 — Missing No-Intro Aftermarket/Private digests, homebrew EEPROM and per-title LCD frame rates

- System — `lynx`
- Impact — medium
- Source keys and contract — Atari Lynx cartridge fact table (`crates/top-cart/src/lynx/catalogue.tsv`, `crates/top-cart/src/lynx/mod.rs`), S-LYNX-CART #384, M-LYNX epic #370

## Question

Which SHA-1 digests, bank geometries, `AUDIN` flags, `93Cxx` EEPROM configurations, ComLynx player limits, and runtime Mikey Timer 0/2 LCD refresh rates apply to No-Intro `Atari - Lynx` (Aftermarket) and (Private) releases, standalone BLL `.o` homebrew, and the unverified commercial/homebrew rows currently marked `unknown` in `catalogue.tsv`?

## Why it matters

While MAME `hash/lynx.xml` (CC0-1.0) covers 119 commercial, prototype, and early aftermarket `.lyx` images and `corpus/testroms/lynx.sha1` covers 22 `.lnx` test/tutorial binaries (`141` rows total), modern Lynx aftermarket cartridges frequently require `93C46`/`93C66`/`93C86` EEPROM or `AUDIN` banking, and commercial Lynx titles program variable LCD refresh rates (commonly 50, 60, or 75 Hz) that are not recorded in MAME's CC0 software list.

## What the references say

MAME `hash/lynx.xml` (`043dda967f580d5d926124c2f866b9e5ce46f663`, CC0-1.0) provides verified SHA-1s, sizes, page granularities, `AUDIN` offset (`alpineg`), and screen rotations (`gauntlet`, `klax`, `klaxp`, `centiped`, `lexis`, `nflfoot`, `raiden`), but omits EEPROM types, Bank-1 NVRAM, ComLynx player counts, and per-title refresh rates. Gearlynx (`29d44b8045`, `src/game_db.h`) indexes entries by CRC32 (not SHA-1) and corroborates `93C46` EEPROM on *Alpine Games* and *MegaPak 1* and 8 KiB Bank-1 NVRAM on *Eye of the Beholder*, plus 8 additional aftermarket CRC32s whose SHA-1s are not present in MAME's CC0 list. No-Intro `Atari - Lynx` (Aftermarket) and (Private) DATs and the owner's stock boot ROM are not present on the research host (`docs/tools/LYNX-ORACLE.md`).

## How it could be settled

Ingesting the owner's No-Intro `Atari - Lynx` (Main, Aftermarket, Private) DATs and BLL `.o` archive hashes offline via a deterministic fact-table refresh, and running the pinned Gearlynx headless oracle (`docs/tools/LYNX-ORACLE.md`) with an owner-supplied stock 512-byte boot ROM to capture per-title Mikey `TIM0BKUP`/`TIM2BKUP` steady-state LCD refresh rates.

## Current implementation choice

Commit only the `141` fully verifiable SHA-1 rows (`119` MAME CC0 `.lyx` + `22` `corpus/testroms/lynx.sha1` `.lnx`) with explicit `unknown` markers for unverified EEPROM, ComLynx, and frame-rate fields; unlisted aftermarket/private images resolve via `.lnx`/`LNX2` headers, ambiguity diagnostics, and explicit user overrides (decision D6).
