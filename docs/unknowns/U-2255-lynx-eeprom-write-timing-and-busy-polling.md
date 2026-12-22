---
system: lynx
component: "`93Cxx` Microwire EEPROM"
question: "How long does real `93Cxx` silicon hold `DO = 0` (`t_WC` ~2–6 ms) during writes/erases vs poll-count or fixed-tick busy models?"
impact: low
impact_note: "EEPROM write-wait loops; Gearlynx 100 `IODAT` polls then ready"
filed_from: "[Atari Lynx cartridge hardware](../../crates/top-core/src/lynx/cart.rs) and [cartridge media/catalogue](../../crates/top-cart/src/lynx/mod.rs) specifications (issue #384) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2255 — `93Cxx` EEPROM write/erase busy duration (`t_WC`) vs poll-count emulation

- System — `lynx`
- Impact — low
- Source keys and contract — Atari Lynx cartridge boundary (`crates/top-core/src/lynx/cart.rs`), S-LYNX-CART #384, M-LYNX epic #370

## Question

How long does a physical `93C46`–`93C86` EEPROM hold `DO = 0` (busy) during a `WRITE` or `ERASE` cycle on Atari Lynx cartridges, and does any title depend on elapsed 16 MHz cycles (`t_WC`) rather than `IODAT` poll count or immediate readiness?

## Why it matters

Real `cc65` and homebrew EEPROM drivers (such as `libsrc/lynx/eeprom46.s`) drop `CS` after `WRITE`, raise `CS` again (`128` `RCART0` writes), switch `IODIR` bit 4 to input, and spin on `BIT IODAT` until bit 4 reads `1`. A title that times out after a fixed number of loop iterations or waits on a Mikey timer instead of polling `IODAT` could disagree between poll-count and cycle-timed busy models.

## What the references say

Microchip datasheets (DS21749, DS21712, DS21132) specify a self-timed internal programming cycle `t_WC` of `2–6 ms` typical (`10 ms` max; `32,000–160,000` ticks at 16 MHz), initiated on the falling edge of `CS` after the last data bit, with `DO` outputting `0` (busy) when `CS` is reasserted until programming completes (`DO = 1`). Gearlynx (`29d44b8045`, `src/eeprom.cpp:277,307,337-357`, `src/mikey_inline.h:145-150`) marks `DO = 0` immediately on the last data clock and flips `DO = 1` after `100` CPU reads of `IODAT` (`$FD8B`) with `IODIR.4 = 0`, independent of elapsed cycles. Felix (`f5a9cda3d0`, `libFelix/EEPROM.hpp:141-143`, `libFelix/EEPROM.cpp:113-130,355-359`) holds `DO = 0` for a fixed `160` ticks (`10 µs`) at 16 MHz. Holani (`7871f5cc6a`, `src/cartridge/eeprom/ee93cxx.rs:212-264`) completes writes in `0` ticks with `DO = 1` immediately.

## How it could be settled

Measuring `DO` (`AUDIN`) ready latency with a Mikey timer or logic analyzer on real `93C46`/`93C66`/`93C86` Lynx cartridges and RetroHQ GameDrive FPGA hardware, and verifying whether any commercial/aftermarket Lynx title uses a timed wait without polling `IODAT`.

## Current implementation choice

Follow Gearlynx (behavioural reference): hold `DO = 0` while programming and release to `DO = 1` after `100` non-debug CPU reads of `IODAT` (`$FD8B`) with `IODIR` bit 4 = `0`.
