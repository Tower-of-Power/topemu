---
system: gb
component: "Mapperless ROM+RAM"
question: "How would a physical mapperless `$08`/`$09` board wire `$A000–$BFFF` SRAM chip-enable: always-enabled via discrete decoding, or gated by a `$0000–$1FFF` latch?"
impact: low
impact_note: "No licensed cartridge shipped with `$08`/`$09`, but homebrew ROMs diverge across emulators."
filed_from: "[Game Boy cartridge](../../crates/top-core/src/gb/cart/mod.rs) and [cartridge resolver](../../crates/top-cart/src/gb/mod.rs) specifications (issue #762) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2050 — Discrete-decoder wiring and RAM gating of mapperless `$08`/`$09` boards

- System — `gb`
- Impact — low
- Source keys and contract — Game Boy cartridge boundary (`crates/top-core/src/gb/cart/mod.rs`), R-CART #762, M-GB epic #742

## Question

How would a physical mapperless ROM+RAM (`$08`) or ROM+RAM+BATTERY (`$09`) cartridge wire `$A000–$BFFF` SRAM chip-enable: always-enabled via discrete address decoding (e.g. 74HC138) with no write gate, or gated by a `$0000–$1FFF` latch?

## Why it matters

No licensed Nintendo cartridge ever shipped with `$08` or `$09`, but homebrew ROMs and test cartridges declaring `$08`/`$09` behave completely differently across emulators depending on whether `$A000–$BFFF` is reachable without an MBC write.

## What the references say

Pan Docs (`src/The_Cartridge_Header.md:214-215`, `src/nombc.md:5-8`, single-source) notes that no licensed game uses `$08`/`$09` and suggests a discrete logic decoder (such as 74HC138) mapping up to 8 KiB SRAM at `$A000–$BFFF`. ares (`ares/gb/cartridge/board/linear.cpp:22-37`, `mia/medium/game-boy.cpp:124-131`) models always-enabled linear SRAM at `$A000–$BFFF`. SameBoy (`Core/mbc.c:17-18`, `Core/memory.c:411-415`) and mGBA (`src/gb/mbc.c:309-313`) map `$08`/`$09` to `NO_MBC` where `ram_enable` starts false and can never be enabled, rendering RAM unreachable. Gambatte (`libgambatte/src/mem/cartridge.cpp:912-913`) routes `$08`/`$09` to `MBC2`.

## How it could be settled

Inspecting any surviving prototype or development PCB built for `$08`/`$09`, or confirming via Nintendo SDK documentation whether a discrete SRAM board ever existed.

## Current implementation choice

Explicitly supported in Tier 1 as always-enabled unbanked linear SRAM at `$A000–$BFFF` sized per `$0149` (volatile for `$08`, battery-backed for `$09`), ignoring writes to `$0000–$7FFF`, following Pan Docs and ares.
