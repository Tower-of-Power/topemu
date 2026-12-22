---
system: a7800
component: "Souper board and BupChip hardware boundaries"
question: "What are the measured Souper cold-start and reset values, undocumented register aliases and timing at the independent BupChip interface?"
impact: medium
filed_from: "[S-A78-CART board specification](../../crates/top-core/src/a7800/cart/mod.rs) and [S-A78-CART container specification](../../crates/top-cart/src/a7800/mod.rs) (issue #581)"
---
# U-1833 — Souper board and BupChip hardware boundaries

- System: `a7800`
- Component: cartridge
- Impact: **medium**

## Question

What are the measured Souper cold-start and reset values, undocumented register aliases and timing at the independent BupChip interface?

## Why it matters

Software that depends on an uninitialized page or audio handshake can differ from the reference emulator.

## What the references say

ProSystem describes mapped EXRAM, registers and MARIA character addressing (single-source). A7800 v5.2 contains no Souper board. PenguiNet identifies the separate mapper and audio hardware in its Rikki & Vikki announcement. See the [S-A78-CART board specification](../../crates/top-core/src/a7800/cart/mod.rs) and [S-A78-CART container specification](../../crates/top-cart/src/a7800/mod.rs) for source locations.

## How it could be settled

Capture cold and warm reset reads and relevant register transactions on an identified board. Compare the command port with BupChip documentation or a hardware capture.

## Current implementation choice

Follow ProSystem for the documented memory map. Keep independent audio capability explicit and report unsupported behavior if the required audio device is unavailable.
