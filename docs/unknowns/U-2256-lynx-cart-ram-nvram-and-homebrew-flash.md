---
system: lynx
component: "Cartridge RAM / flash"
question: "What exact Bank-1 wiring and fill byte did *Eye of the Beholder* 8 KiB NVRAM use, how are `LNX2` RAM banks wired, and does any title write NOR flash in-console?"
impact: medium
impact_note: "*Eye of the Beholder* saves and homebrew flash carts; Gearlynx 8 KiB Bank-1 RAM (`32 B` pages, `$00` fill), flash read-only"
filed_from: "[Atari Lynx cartridge hardware](../../crates/top-core/src/lynx/cart.rs) and [cartridge media/catalogue](../../crates/top-cart/src/lynx/mod.rs) specifications (issue #384) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2256 — On-board cartridge RAM/NVRAM and homebrew parallel NOR flash writes

- System — `lynx`
- Impact — medium
- Source keys and contract — Atari Lynx cartridge boundary (`crates/top-core/src/lynx/cart.rs`) and media resolver (`crates/top-cart/src/lynx/mod.rs`), S-LYNX-CART #384, M-LYNX epic #370

## Question

What exact Bank-1 addressing, page size, power-on fill byte, and write-enable gating did the NuFX *Eye of the Beholder* 8 KiB NVRAM board (`HN58C65P` / battery SRAM) use, how are `LNX2` volatile/persistent RAM banks wired, and does any Atari Lynx cartridge execute in-console JEDEC SDP write/erase sequences (`$555/$2AA`) against parallel NOR flash (`SST39SF040` / `M29F040`)?

## Why it matters

*Eye of the Beholder* requires writable persistent Bank-1 memory to save party progress, whereas mapping writable RAM unconditionally onto every empty Bank 1 (as Handy/Mednafen did) diverges from real mask-ROM cartridges. Parallel NOR flash chips are common on homebrew PCBs, so knowing whether `/WE` is ever driven from the console determines whether flash programming belongs in `top-core`.

## What the references say

Gearlynx (`29d44b8045`, `src/media.cpp:232-238,266-312,920-924`, `src/media_inline.h:354-362,566-590`) enables 8 KiB persistent Bank-1 RAM (`page_size = 32` bytes × 256 pages, initialized to `$00` on reset) specifically for *Eye of the Beholder* hashes, and supports arbitrary volatile/persistent RAM banks in `LNX2` headers (initialized to `$FF`). Legacy Handy/Mednafen (`1.32.1`, `cart.cpp:365-380`) unconditionally maps a 64 KiB writable RAM bank (`$FF` filled) whenever `bank1_page_size == 0`. Felix (`f5a9cda3d0`), Holani (`7871f5cc6a`), and MAME (`043dda967f`) do not implement Bank-1 NVRAM or in-console NOR flash programming. Community reproduction PCBs for *Eye of the Beholder* confirm an 8 KiB parallel NVRAM (`HN58C65P`) on Bank 1, and no released software is known to execute in-console JEDEC parallel flash writes.

## How it could be settled

Inspecting surviving NuFX *Eye of the Beholder* prototype PCB schematics (verifying `A0–A4` / `A12–A19` / `/CART1` / `/WE` wiring and erased cell fill `$00` vs `$FF`), and documenting any homebrew board that wires `/WE` for in-console NOR flash writes.

## Current implementation choice

Follow Gearlynx (behavioural reference): map 8 KiB persistent Bank-1 RAM (`32 B` pages, `$00` initial fill) for *Eye of the Beholder*, support explicit `LNX2` RAM/persistent-RAM bank descriptors (`$FF` initial fill), leave unpopulated Bank 1 read-only (`$FF`) on standard ROM carts, and treat parallel NOR flash boards as read-only ROM.
