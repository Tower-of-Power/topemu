---
system: a7800
component: "BankSet bus handoff at HALT and Φ2"
question: "Does every BankSet hardware revision select the MARIA view on the second falling Φ2 edge after HALT, and which read sees the transition on handoff and release?"
impact: medium
filed_from: "[S-A78-CART board specification](../../crates/top-core/src/a7800/cart/mod.rs) and [S-A78-CART container specification](../../crates/top-cart/src/a7800/mod.rs) (issue #581)"
---
# U-1830 — BankSet bus handoff at HALT and Φ2

- System: `a7800`
- Component: cartridge
- Impact: **medium**

## Question

Does every BankSet hardware revision select the MARIA view on the second falling Φ2 edge after HALT, and which read sees the transition on handoff and release?

## Why it matters

Reads close to the bus handoff may return different ROM or RAM pages.

## What the references say

The BankSet designers document the two-edge delay. A7800 v5.2 uses a MARIA DMA-active marker and does not model this electrical phase in the cartridge (single-source, A7800). See the [S-A78-CART board specification](../../crates/top-core/src/a7800/cart/mod.rs) and [S-A78-CART container specification](../../crates/top-cart/src/a7800/mod.rs) for source locations.

## How it could be settled

Capture HALT, Φ2, address and data on identified boards while reading distinguishable values from both views around assertion and release.

## Current implementation choice

Select the bankset from the master of each actual cartridge read. Use the console timing contract for bus ownership.
