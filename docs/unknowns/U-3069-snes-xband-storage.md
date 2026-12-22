---
system: snes
component: "XBAND storage"
question: "Which SRAM banks retain data, and did any SNES retail variant use writable flash?"
impact: medium
impact_note: "preserving XBAND accounts, mail and patch state"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3069 — What storage survives power loss on each SNES XBAND board?

- **System** — Super NES / Super Famicom XBAND.
- **Impact** — medium — preserving XBAND accounts, mail and patch state.
- **Source keys and contract** — [S-SNES-XBAND](../../crates/top-core/src/snes/xband.rs).
  Retail component survey and patent storage design. XBAND durable storage and child battery storage have independent keys.

## Question

Are both 32 KiB SRAM chips backed on all surveyed revisions, and did a retail SNES board provide programmable flash as persistent storage?

## Why it matters

A wrong retention map can erase OS state on reopen or make volatile memory persist. Putting the child save in the XBAND namespace breaks ordinary game-save reuse.

## What the references say

Fullsnes (single-source, nocash) reports a 64 KiB SRAM aperture, two SRAM chips and a battery, with uncertainty about which chips are backed. Catapult (official design) specifies 64 KiB battery-backed SRAM and allows flash EPROM as an alternative. The surveyed SNES boards identify a program ROM and SRAM rather than verified programmable flash.

## How it could be settled

Identify the battery supply and chip select wiring for each SRAM chip. Write distinguishable test markers on test media, power-cycle both regions and read them back. Identify any flash-capable retail PCB and demonstrate its flash identity and write sequence before adding a flash profile.

## Current implementation choice

Stage 1 only. Per-board XBAND storage stays independent of the child game save. Do not initialize a flash programmer from the patent option alone.
