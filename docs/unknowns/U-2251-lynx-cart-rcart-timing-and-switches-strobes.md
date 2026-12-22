---
system: lynx
component: "Cartridge bus / `RCART0`–`RCART1`"
question: "What are the exact 16 MHz costs of `RCART0`/`RCART1` reads/writes, `SWITCHES` (`$FCB1`) strobe bits 1–2, and unpopulated `RCART1` readback?"
impact: medium
impact_note: "streaming loader timing and `RCART1` probes; Gearlynx +7/0 cycles, bits 1–2=0, `$FF`"
filed_from: "[Atari Lynx cartridge hardware](../../crates/top-core/src/lynx/cart.rs) and [cartridge media/catalogue](../../crates/top-cart/src/lynx/mod.rs) specifications (issue #384) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2251 — `RCART0`/`RCART1` cycle timing, `SWITCHES` strobe bits and unpopulated `RCART1` readback

- System — `lynx`
- Impact — medium
- Source keys and contract — Atari Lynx cartridge boundary (`crates/top-core/src/lynx/cart.rs`), S-LYNX-CART #384, M-LYNX epic #370

## Question

What are the exact 16 MHz bus cycle costs of `RCART0` (`$FCB2`) and `RCART1` (`$FCB3`) reads and writes on Lynx I and Lynx II, what do `SWITCHES` (`$FCB1`) bits 1–2 (`CART0`/`CART1` strobe inactive) report to software, and what byte does reading an unpopulated `RCART1` bank return?

## Why it matters

Streaming loaders and timing-sensitive decompression routines depend on `RCART0` wait states; diagnostic probes and hardware checks can inspect `SWITCHES` bits 1–2 or read `RCART1` on single-bank cartridges.

## What the references say

Period Epyx/Atari documentation quotes 15 ticks (at 16 MHz) for cartridge reads and 5-tick blind writes. Gearlynx (`29d44b8045`, `src/bus.h:45-50`, `src/suzy_inline.h:384-425,748-778`, `src/input_inline.h:122-125`, `src/media_inline.h:341-345`) injects `+7` bus cycles on `RCART0`/`RCART1` reads, `0` extra cycles on writes, returns `0` for `SWITCHES` bits 1–2, and returns `$FF` on unpopulated bank reads. Felix (`f5a9cda3d0`, `libFelix/Suzy.cpp:183-198`, `libFelix/Cartridge.cpp:136-146`) returns constant `1` for `SWITCHES` bits 1–2 and returns the `JOYSTICK` (`$FCB0`) register mirror on `RCART1` reads while still incrementing the ripple counter. Holani (`7871f5cc6a`, `src/consts.rs:73-75`, `src/cartridge/mod.rs:403-448`) models `14` (`15 - 1`) ticks for reads, `5` ticks for writes, clears `SWITCHES` bits 1–2 during an active cart transfer, and returns `$FF` on `RCART1`. Mednafen (`1.32.1`, `cart.h:76-77`) models 15 ticks for both reads and writes.

## How it could be settled

A 16 MHz timer benchmark (using Mikey Timer 6) and `SWITCHES`/`RCART1` readback probe executed on real Atari Lynx I and Lynx II hardware with a standard single-bank cartridge inserted (and logic-analyzer capture of `/CART0` and `/CART1`).

## Current implementation choice

Follow Gearlynx (behavioural reference): inject `+7` bus cycles on `RCART0`/`RCART1` reads and `0` extra cycles on writes, leave `SWITCHES` bits 1–2 clear (`0`), and return `$FF` when reading an unpopulated bank (while advancing the ripple counter).
