---
system: lynx
component: "Cartridge bus / power"
question: "How do `SYSCTL1` bit 1 and `IODAT` bit 1 gate cartridge power, and what do the 74HC164 shifter and 74HC4040 counter hold on reset or power cycling?"
impact: low
impact_note: "power-on and soft-power probes; Gearlynx ignores `SYSCTL1.1`, resets both to 0"
filed_from: "[Atari Lynx cartridge hardware](../../crates/top-core/src/lynx/cart.rs) and [cartridge media/catalogue](../../crates/top-cart/src/lynx/mod.rs) specifications (issue #384) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2250 — Cartridge soft-power gating and shift-register/counter reset state

- System — `lynx`
- Impact — low
- Source keys and contract — Atari Lynx cartridge boundary (`crates/top-core/src/lynx/cart.rs`), S-LYNX-CART #384, M-LYNX epic #370

## Question

How do `SYSCTL1` (`$FD87`) bit 1 (cartridge power) and `IODAT` (`$FD8B`) bit 1 (cartridge address data / soft-power gate) physically gate power to the cartridge ROM, `74HC164` shift register, and `74HC4040` ripple counter on Lynx I and Lynx II boards, and what state do the shift register and ripple counter hold immediately after power-on or soft-power cycling?

## Why it matters

Software or hardware probes that toggle `SYSCTL1` bit 1 low/high or read `RCART0` before explicitly shifting a block number observe different behavior depending on whether `SYSCTL1.1 = 0` powers down the cartridge and clears the shift register and counter.

## What the references say

Gearlynx (`29d44b8045`, `src/mikey_inline.h:287-298`, `src/media_inline.h:270-291`) ignores `SYSCTL1` bit 1 completely and initializes both the shift register and 11-bit counter to `0` on console reset. Felix (`f5a9cda3d0`, `libFelix/ParallelPort.cpp:29`, `libFelix/Cartridge.cpp:91-93`) hooks `IODAT` bit 1 (`== 0`) to a stub `setPower` method that does nothing. Holani (`7871f5cc6a`, `src/mikey/mod.rs:745-755`, `src/cartridge/mod.rs:425`) gates both shift-register clocking and `RCART0` reads on `SYSCTL1` bit 1 and resets the shifter and counter on `SYSCTL1` bit 1 `0 -> 1`. MAME (`043dda967f`, `src/mame/atari/lynx_m.cpp:1768-1780`) zeroes both shifter and counter whenever `SYSCTL1` bit 1 is `0`.

## How it could be settled

A 65SC02 test ROM running on real Atari Lynx I and Lynx II hardware that shifts a known non-zero page, toggles `SYSCTL1` bit 1 (and `IODAT` bit 1) low then high, and reads `RCART0` to verify whether the shift register and ripple counter lost state or returned `$FF` while powered down.

## Current implementation choice

Follow Gearlynx (behavioural reference): `SYSCTL1` bit 1 does not power-gate `RCART0` or reset cartridge state; the 8-bit shift register and 11-bit ripple counter reset to `0` on console reset.
