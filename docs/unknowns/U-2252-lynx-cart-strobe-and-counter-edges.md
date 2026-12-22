---
system: lynx
component: "Cartridge shifter / counter"
question: "Does `SYSCTL1.0 = 1` hold the ripple counter cleared regardless of `IODAT.1`, and does `IODIR.1` gate shift-register serial input?"
impact: low
impact_note: "edge-case loaders; Gearlynx holds counter at 0 while strobe high, latches `IODAT.1` unconditionally"
filed_from: "[Atari Lynx cartridge hardware](../../crates/top-core/src/lynx/cart.rs) and [cartridge media/catalogue](../../crates/top-cart/src/lynx/mod.rs) specifications (issue #384) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2252 — Strobe-high counter hold and `IODIR` bit-1 gating of shift-register data

- System — `lynx`
- Impact — low
- Source keys and contract — Atari Lynx cartridge boundary (`crates/top-core/src/lynx/cart.rs`), S-LYNX-CART #384, M-LYNX epic #370

## Question

Does holding `SYSCTL1` (`$FD87`) bit 0 (Cart Address Strobe) high asynchronously clear and inhibit the `74HC4040` ripple counter regardless of `IODAT` bit 1, and does configuring `IODIR` (`$FD8A`) bit 1 as input prevent `IODAT` bit 1 writes from driving the `74HC164` serial data pin?

## Why it matters

Edge-case cartridge address loaders or hardware test ROMs that write `IODAT` before enabling `IODIR` bit 1, or access `RCART0` while `SYSCTL1` bit 0 remains high, behave differently depending on whether the counter stays held at `0` and whether `IODIR` gates the serial input.

## What the references say

Gearlynx (`29d44b8045`, `src/media_inline.h:270-302`, `src/mikey_inline.h:332`), Felix (`f5a9cda3d0`, `libFelix/Cartridge.cpp:74-89,159-168`), and Mednafen (`1.32.1`, `cart.cpp:436-490`) agree that `SYSCTL1` bit 0 = `1` clears the counter to `0` and inhibits counter increments on `RCART0`/`RCART1`, while clocking the 8-bit shifter on the `0 -> 1` rising edge. Holani (`7871f5cc6a`, `src/mikey/mod.rs:750-753`) resets the counter only when `IODAT` bit 1 is `1` during a `SYSCTL1` write. For `IODIR` bit 1 gating, Gearlynx (`src/mikey_inline.h:332`) latches `IODAT` bit 1 unconditionally on `$FD8B` writes, whereas Felix (`libFelix/ParallelPort.cpp:26-30`) updates the shift-register data input only when `IODIR` bit 1 = `1`.

## How it could be settled

A hardware probe on real Lynx I and Lynx II consoles that performs `RCART0` reads with `SYSCTL1.0 = 1` and shifts bits into the `74HC164` with `IODIR.1 = 0` versus `IODIR.1 = 1`, checking which cartridge page is selected.

## Current implementation choice

Follow Gearlynx (behavioural reference): `SYSCTL1` bit 0 = `1` holds the ripple counter cleared at `0` and inhibits `RCART0`/`RCART1` increments, and `IODAT` bit 1 updates the shift-register serial data input unconditionally on `$FD8B` writes.
