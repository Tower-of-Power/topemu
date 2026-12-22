---
system: lynx
component: "`93Cxx` Microwire EEPROM"
question: "Should `93C56`/`93C76` use Microchip's padded `8/9` & `10/11` address frames or Gearlynx's `7/8` & `9/10`, should `ERAL`/`WRAL` execute, and which `A1` edge clocks?"
impact: medium
impact_note: "`93C56`/`93C76` homebrew saves; Gearlynx shorter widths, `ERAL`/`WRAL` no-op, `A1` rising edge"
filed_from: "[Atari Lynx cartridge hardware](../../crates/top-core/src/lynx/cart.rs) and [cartridge media/catalogue](../../crates/top-cart/src/lynx/mod.rs) specifications (issue #384) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2254 — `93C56`/`93C76` wire address width, `ERAL`/`WRAL` support and `A1` clock edge

- System — `lynx`
- Impact — medium
- Source keys and contract — Atari Lynx cartridge boundary (`crates/top-core/src/lynx/cart.rs`), S-LYNX-CART #384, M-LYNX epic #370

## Question

Should emulated `93C56` and `93C76` EEPROMs expect the Microchip datasheet padded address frame (`8/9` bits for `93C56` and `10/11` bits for `93C76` with MSB don't-care) or Gearlynx's shorter `7/8` and `9/10` bit frames, should bulk commands `ERAL` and `WRAL` be executed, and on which exact ripple-counter transition does the EEPROM sample `CLK` (`A1`)?

## Why it matters

On real Microchip `93C56` and `93C76` silicon, sending one fewer address bit shifts every data bit and opcode boundary by one clock, corrupting reads and writes. Conversely, homebrew drivers tested only against emulators that omit the don't-care MSB would misalign against real silicon.

## What the references say

Microchip datasheets (DS21712 for `93C56`/`93C66`, DS21132 / DS20001749 for `93C76`/`93C86`) and Felix (`f5a9cda3d0`, `libFelix/EEPROM.cpp:10-46,161-177,315-353`) specify `8`-bit (x16) / `9`-bit (x8) wire address frames for `93C56` (identical to `93C66`, MSB don't-care) and `10`-bit (x16) / `11`-bit (x8) wire address frames for `93C76` (identical to `93C86`, MSB don't-care), and execute `ERAL` and `WRAL`. Gearlynx (`29d44b8045`, `src/eeprom.cpp:128-159,240-257,365-391`) uses `7/8` address bits for `93C56` and `9/10` for `93C76`, treats `ERAL`/`WRAL` as no-ops, and clocks on the `0 -> 1` rising edge of counter bit 1 (`A1`: `0b01 -> 0b10`). Felix (`libFelix/Cartridge.cpp:163`) instead ticks the EEPROM when `(counter & 3) == 2` before incrementing (`0b10 -> 0b11`). Holani (`7871f5cc6a`, `src/cartridge/eeprom/ee93cxx.rs:103-112`) has off-by-one address widths across all chip types. No currently catalogued commercial or homebrew Lynx title in Gearlynx's database uses `93C56` or `93C76`.

## How it could be settled

Testing real Microchip `93C56` and `93C76` cartridges (plus RetroHQ GameDrive FPGA emulation) with a Lynx EEPROM probe ROM exercising `READ`, `WRITE`, `ERAL`, and `WRAL` across both padded and unpadded frame lengths.

## Current implementation choice

Follow Gearlynx (behavioural reference) as the provisional contract (`93C46=6/7`, `93C56=7/8`, `93C66=8/9`, `93C76=9/10`, `93C86=10/11` address bits; `ERAL`/`WRAL` no-op; `CLK` rising edge on `A1` `0 -> 1`), tagged `single-source (Gearlynx)` in tests so it can be aligned to Microchip silicon if hardware-tested `93C56`/`93C76` titles require the padded frame.
