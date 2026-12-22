---
system: a7800
component: "Inline battery RAM metadata and wiring"
question: "Which specific 8 KiB and 16 KiB cartridge variants have battery-backed RAM, how are their chips decoded, and is there a producer-defined A78 v3/v4 extension that announces it?"
impact: medium
filed_from: "[S-A78-CART board specification](../../crates/top-core/src/a7800/cart/mod.rs) and [S-A78-CART container specification](../../crates/top-cart/src/a7800/mod.rs) (issue #581)"
---
# U-1832 — Inline battery RAM metadata and wiring

- System: `a7800`
- Component: cartridge
- Impact: **medium**

## Question

Which specific 8 KiB and 16 KiB cartridge variants have battery-backed RAM, how are their chips decoded, and is there a producer-defined A78 v3/v4 extension that announces it?

## Why it matters

A guessed flag or span can make volatile RAM persist or lose an existing save.

## What the references say

The documented A78 v3/v4 RAM selectors describe capacity and banking, and the separate save bits request external devices. Stolberg documents an 8 KiB battery-backed Monitor Cartridge revision (period notes), but that does not establish a general cartridge header encoding. See the [S-A78-CART board specification](../../crates/top-core/src/a7800/cart/mod.rs) and [S-A78-CART container specification](../../crates/top-cart/src/a7800/mod.rs) for source locations.

## How it could be settled

Find dated producer documentation or matching physical PCBs and headered images. Verify which locations retain data across controlled power cycles.

## Current implementation choice

Represent volatility independently of RAM capacity/address decode. A catalogue fact or explicit board configuration supplies internal persistence.
