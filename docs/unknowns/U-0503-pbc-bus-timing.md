---
system: md / pbc
component: "PBC bus waits and regional timing"
question: "Does the host stretch Z80 cartridge, WRAM or VDP cycles? What happens on overlapping VDP requests, and does a PAL PBC follow the nominal H32 frame schedule? These affect polling loops and raster effects."
impact: unrated
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0503 — PBC bus waits and regional timing

## Question and impact

Does the host stretch Z80 cartridge, WRAM or VDP cycles? What happens on overlapping VDP requests, and does a PAL PBC follow the nominal H32 frame schedule? These affect polling loops and raster effects.

## What the references say

The [Genesis SMS-program VRAM trace](https://www.smspower.org/forums/16485-GenesisMode4VRAMTiming#95841) measures active-line service (hw-measured). It does not record Z80 /WAIT or a PAL frame. Host timing (`crates/top-vdp/src/lib.rs`) gives nominal regional clock ratios (consensus) and measured H32 geometry.

## How it could be settled

On identified NTSC and PAL boards record MCLK, Z80 clock, /WAIT, /M1, /MREQ, /IORQ, VRAM strobes and sync. Compare isolated and consecutive transactions in active video and blanking. Count lines between frame interrupts.

## Current implementation choice

Use the regional ratios, zero added waits and ordered byte-service rule in the `PBC timing table` (`crates/top-vdp/src/ports/pbc.rs`). [HACK-0012](../hacks/HACK-0012-md-pbc-mode4-slot-phase.md) tracks the provisional phase and blanking service.
