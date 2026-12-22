---
system: nes
component: "PPU warm-up release phase"
question: "At which master half-tick does the write gate release on RP2C02G and RP2C07 for each CPU/PPU alignment, and does the UA6538 Dendy profile use the same release event?"
impact: medium
impact_note: "determines the first accepted write after a shared CPU/PPU reset"
filed_from: "NES PPU research (#499)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1110 — PPU warm-up release phase

- System — `nes`
- Impact — medium
- Source keys and contract — [Ricoh PPU specification](../../crates/top-ppu/src/lib.rs), S-NES-PPU #499, M-NES epic #353

## Question

At which master half-tick does the write gate release on RP2C02G and RP2C07 for each CPU/PPU alignment, and does the UA6538 Dendy profile use the same release event?

## Why it matters

Determines the first accepted write after a shared CPU/PPU reset.

## What the references say

[PPU power up state](https://www.nesdev.org/wiki/PPU_power_up_state) reports CPU-side observations near 29,658 NTSC and 33,132 PAL cycles. Mesen2 (`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`, `Core/NES/NesPpu.cpp:452–485,523–557,1368–1399`) optionally gates the four writes until the first pre-render line starts. ares (`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`, `ares/fc/ppu/ppu.cpp:118–134`, `ares/fc/ppu/memory.cpp:79–169`) initializes the device and accepts writes without a corresponding startup gate.

## How it could be settled

Sweep writes around first pre-render using a triggered reset and known CPU/PPU offsets. Record the first visible side effect of each port on NTSC, PAL and a named UA6538 board.

## Current implementation choice

Release the gate at first pre-render dot 0 when the PPU itself was reset. The Dendy profile provisionally uses the same raster-relative event.
