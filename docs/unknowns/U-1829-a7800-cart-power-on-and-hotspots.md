---
system: a7800
component: "Bank latch power-on state and write decode"
question: "What state do the period cartridge latches assume before the first hotspot write, and what are the exact Absolute and Activision hotspot response boundaries on the hardware?"
impact: medium
filed_from: "[S-A78-CART board specification](../../crates/top-core/src/a7800/cart/mod.rs) and [S-A78-CART container specification](../../crates/top-cart/src/a7800/mod.rs) (issue #581)"
---
# U-1829 — Bank latch power-on state and write decode

- System: `a7800`
- Component: cartridge
- Impact: **medium**

## Question

What state do the period cartridge latches assume before the first hotspot write, and what are the exact Absolute and Activision hotspot response boundaries on the hardware?

## Why it matters

A cartridge may read from the switched window during initialization, and atypical writes can change the bank.

## What the references say

A7800 v5.2 initializes mapped bank selection to zero and limits writes on the Absolute and Activision profiles. ProSystem differs on both write decoders. The traced SuperGame board uses a 74LS374 without a reset pin, and the Stolberg guide only confirms the hotspots used by the games. See the [S-A78-CART board specification](../../crates/top-core/src/a7800/cart/mod.rs) and [S-A78-CART container specification](../../crates/top-cart/src/a7800/mod.rs) for source locations.

## How it could be settled

Trace bank-select outputs over repeated power cycles, soft resets and writes covering both documented and disputed address/value boundaries.

## Current implementation choice

Use the reset and hotspot profile described by A7800, including the leading EXROM bank as the initial switched bank of its 144 KiB variant.
