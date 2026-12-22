---
system: a7800
component: "Dual-POKEY and XM IRQ/audio wiring"
question: "Which PAL retail revisions retain the traced NTSC POKEY wiring, and which dual-POKEY or XM revisions connect IRQ, expose separate outputs or change the mono sums and gains?"
impact: medium
filed_from: "[S-A78-CART board specification](../../crates/top-core/src/a7800/cart/mod.rs) and [S-A78-CART container specification](../../crates/top-cart/src/a7800/mod.rs) (issue #581)"
---
# U-1831 — Dual-POKEY and XM IRQ/audio wiring

- System: `a7800`
- Component: cartridge
- Impact: **medium**

## Question

Which PAL retail revisions retain the traced NTSC POKEY wiring, and which dual-POKEY or XM revisions connect IRQ, expose separate outputs or change the mono sums and gains?

## Why it matters

Routing changes whether SALLY services audio IRQ and how mixed audio reaches the console.

## What the references say

The traced Ballblazer C026461 Rev A and Commando C301105-001 mark the POKEY IRQ and cart edge IRQ pins disconnected. MAME does not confirm the PAL PCB assignments. Atari C025231-001 routes a single external audio conductor. A7800 v5.2 supplies a mono XM mix with no sound IRQ callback (single-source, A7800). See the [S-A78-CART board specification](../../crates/top-core/src/a7800/cart/mod.rs) and [S-A78-CART container specification](../../crates/top-cart/src/a7800/mod.rs) for source locations.

## How it could be settled

Test continuity on the PAL boards and representative modern boards. Capture each source in isolation at the cartridge contact and any dedicated stereo output. Observe the cartridge IRQ line while firing one source at a time.

## Current implementation choice

Use disconnected stock POKEY IRQ, explicit per-device routing for supported modern profiles, and the stock console mono output. Use the A7800 XM mix as the emulation baseline.
