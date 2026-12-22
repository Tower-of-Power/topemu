---
system: gb
component: "Board contention and color I/O"
question: "Which OAM/VRAM DMA conflicts, prohibited-window aliases and compatibility I/O gates vary by SoC revision, cartridge and access phase?"
impact: high
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2041 — Board contention and color I/O

- System — `gb`
- Impact — high
- Source keys and contract — R-SYS #761, M-GB #742

## Question

Which OAM/VRAM DMA conflicts, prohibited-window aliases and compatibility I/O gates vary by SoC revision, cartridge and access phase?

## Why it matters

HRAM-based DMA routines, color tile streaming and device-detection homebrew can depend on bank selection, retained data and I/O readbacks during contention.

## What the references say

[R-SYS board](../../crates/top-core/src/gb/board.rs) notes 1, 3 and 7 cite SameBoy for the early color prohibited-window alias masks, RP, compatibility read gating and byte-slot conflict behavior (single-source (SameBoy)). Pan Docs distinguishes broad prohibited-window families and gives different compatibility read and HDMA cancellation rules (single-source where unmeasured). The pinned Mooneye CGB boot I/O fixture reports FF6C as FF, consistent with the boot-set priority bit, while the programmed behavior remains unverified across revisions. Gambatte supplies named DMA tests without a confirmed full model matrix.

## How it could be settled

Run read/write sweeps on each revision around the first and last DMA slots, including distinct data in each bank, cart bus patterns, simultaneous DMAs and PPU access-gate changes. Use paired native and compatibility fixtures for the I/O read masks and FF50 lock. Record RP with receiver enable both clear and set, leaving endpoint protocol tests to #769.

## Current implementation choice

Use the board header’s SameBoy alias, register and arbitration predicates and the R-PPU gate interface. Carry source offset, bus value, strobe and direction so later measurements can refine each conflict.
