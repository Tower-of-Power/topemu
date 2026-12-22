---
system: lynx
component: "Cartridge `AUDIN` wiring"
question: "What level does an `AUDIN`-banked cartridge see when `IODIR` bit 4 is input, and how does it interact with dual `AUDIN` + EEPROM boards?"
impact: medium
impact_note: "*Alpine Games* and 1 MiB carts; Gearlynx clears cart AUDIN to 0 when `IODIR.4 = 0`, undriven readback 1"
filed_from: "[Atari Lynx cartridge hardware](../../crates/top-core/src/lynx/cart.rs) and [cartridge media/catalogue](../../crates/top-cart/src/lynx/mod.rs) specifications (issue #384) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2253 — `AUDIN` bank-select level when `IODIR` bit 4 is input

- System — `lynx`
- Impact — medium
- Source keys and contract — Atari Lynx cartridge boundary (`crates/top-core/src/lynx/cart.rs`), S-LYNX-CART #384, M-LYNX epic #370

## Question

On `AUDIN`-banked cartridges (such as *Alpine Games* or 1 MiB homebrew boards), what logic level does the cartridge's `AUDIN` address pin see when Mikey `IODIR` (`$FD8A`) bit 4 is cleared to `0` (input / high-impedance), and how does that interact with dual `AUDIN` + `93Cxx` EEPROM cartridges?

## Why it matters

*Alpine Games* uses `AUDIN` both as an extra ROM bank-select line and as the bidirectional `DI`/`DO` pin for its `93C46` EEPROM. When software switches `IODIR` bit 4 back to input (for EEPROM readback or after bank selection), the cartridge ROM bank selected depends on pull-up/pull-down resistors on the board and Mikey's pad circuitry.

## What the references say

Gearlynx (`29d44b8045`, `src/mikey_inline.h:138-153,314-317,338-339`, `src/media_inline.h:444-458`) forces the cartridge's internal `audin_value` bank-select to `false` (`0`) whenever `IODIR` bit 4 = `0`, while returning `1` on CPU reads of `IODAT` bit 4 when no EEPROM or SD cart drives it, and falls back to Bank 0 / Bank 1 if Bank 0A / Bank 1A is empty. Felix (`f5a9cda3d0`, `libFelix/ParallelPort.cpp:32-35`, `libFelix/Cartridge.cpp:40-67`) updates `mAudIn` only when `IODIR` bit 4 = `1` and retains the previous latched level when `IODIR` bit 4 transitions to `0`. Holani (`7871f5cc6a`, `src/mikey/mod.rs:769-775`) updates the cartridge `AUDIN` pin from `IODAT` bit 4 unconditionally without checking `IODIR` bit 4.

## How it could be settled

Measuring pin 32 (`AUDIN`) voltage on a real Lynx I/II console with a standard cart and with an *Alpine Games* PCB when `IODIR.4` transitions from `1` (`IODAT.4 = 1`) to `0`, and verifying which ROM half `RCART0` reads.

## Current implementation choice

Follow Gearlynx (behavioural reference): `AUDIN` bank selection reflects `IODAT` bit 4 only while `IODIR` bit 4 = `1`, clearing to `0` when `IODIR` bit 4 = `0` (while undriven CPU reads of `IODAT` bit 4 default to `1`), with unpopulated Bank 0A/1A aliasing Bank 0/1.
