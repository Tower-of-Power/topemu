---
system: a7800
component: "Development and monitor media revisions"
question: "Which exact PCB and monitor revision matches the 8 KiB program dump 1cddbc51c924f38ee7f7587bc608aaa71bb16c24, and which host-link and decode features are required to run the Atari Dev Card dump?"
impact: medium
filed_from: "[S-A78-CART board specification](../../crates/top-core/src/a7800/cart/mod.rs) and [S-A78-CART container specification](../../crates/top-cart/src/a7800/mod.rs) (issue #581)"
---
# U-1834 — Development and monitor media revisions

- System: `a7800`
- Component: cartridge
- Impact: **medium**

## Question

Which exact PCB and monitor revision matches the 8 KiB program dump 1cddbc51c924f38ee7f7587bc608aaa71bb16c24, and which host-link and decode features are required to run the Atari Dev Card dump?

## Why it matters

Both payloads can be misclassified as ordinary linear carts. Monitor revision affects RAM persistence and available operating modes.

## What the references say

Stolberg describes a 4 KiB early Monitor Cart and a later two-mode battery-backed board. The local sample is 8 KiB; the sample measurement establishes its identity and size only. The C300358 schematic establishes the 16 KiB Dev Card EPROM, SRAM and separate PIA, while MAME marks the board unsupported. See the [S-A78-CART board specification](../../crates/top-core/src/a7800/cart/mod.rs) and [S-A78-CART container specification](../../crates/top-cart/src/a7800/mod.rs) for source locations.

## How it could be settled

Compare identified monitor hardware and verified ROM revisions. Obtain a Dev Card memory map or named board trace for EPROM/RAM, PIA and host-link transfers.

## Current implementation choice

Identify the payload roles by hash and leave unresolved hardware explicit. Do not select an ordinary ROM or POKEY cart to stand in for the Dev Card.
