---
system: a7800
component: "Small cartridge RAM decode"
question: "Which other PCB revisions mirror or partially decode their 8 KiB SRAM, and does the 2 KiB Rescue on Fractalus circuit decode beyond $4fff?"
impact: medium
filed_from: "[S-A78-CART board specification](../../crates/top-core/src/a7800/cart/mod.rs) and [S-A78-CART container specification](../../crates/top-cart/src/a7800/mod.rs) (issue #581)"
---
# U-1828 — Small cartridge RAM decode

- System: `a7800`
- Component: cartridge
- Impact: **medium**

## Question

Which other PCB revisions mirror or partially decode their 8 KiB SRAM, and does the 2 KiB Rescue on Fractalus circuit decode beyond $4fff?

## Why it matters

CPU and MARIA may read different bytes at the edges of the RAM aperture if a mirror is assumed.

## What the references say

The Stolberg guide documents $6000–$7fff on 8 KiB SuperGame boards and duplicated 256-byte pages at $4000–$4fff on Rescue on Fractalus (period notes). The traced C300565 sheet 1 confirms the high-half decode for its 6264 configuration. A7800 v5.2 uses a larger window in the generic profile (single-source, A7800). See the [S-A78-CART board specification](../../crates/top-core/src/a7800/cart/mod.rs) and [S-A78-CART container specification](../../crates/top-cart/src/a7800/mod.rs) for source locations.

## How it could be settled

On each named revision, trace the SRAM select pins or sample aliasing by reading after distinct writes throughout $4000–$7fff. Confirm the Fractalus upper range with an identified board or schematic.

## Current implementation choice

Use the traced high-half window for C300565 with 6264 and the documented 4 KiB mirrored aperture for Fractalus. Treat the rest of the Fractalus RAM window as unclaimed.
