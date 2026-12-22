---
system: nes
component: "PAL and Dendy VBlank/NMI sampling"
question: "For RP2C07 and UA6538, which CPU/PPU phases around VBlank dots 0–2 suppress the VBlank flag or prevent the CPU from capturing the /NMI pulse, including $2000 toggles near pre-render?"
impact: high
impact_note: "a different phase window changes whether a poll sees VBlank or the CPU sees an interrupt"
filed_from: "NES PPU research (#499)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1111 — PAL and Dendy VBlank/NMI sampling

- System — `nes`
- Impact — high
- Source keys and contract — [Ricoh PPU specification](../../crates/top-ppu/src/lib.rs), S-NES-PPU #499, M-NES epic #353

## Question

For RP2C07 and UA6538, which CPU/PPU phases around VBlank dots 0–2 suppress the VBlank flag or prevent the CPU from capturing the /NMI pulse, including $2000 toggles near pre-render?

## Why it matters

A different phase window changes whether a poll sees VBlank or the CPU sees an interrupt.

## What the references say

[PPU frame timing](https://www.nesdev.org/wiki/PPU_frame_timing) publishes the NTSC suppression windows and explicitly limits their confirmation to NTSC. Mesen2 (`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`, `Core/NES/NesPpu.cpp:332–348,523–594,1335–1344`) uses the same flag rules relative to the regional VBlank line. ares (`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`, `ares/fc/ppu/ppu.cpp:64–74`) splits the internal VBlank hold, status update and line update across different dots.

## How it could be settled

Capture PPU register strobes, /NMI and CPU M2 on retail PAL NES and representative Dendy boards. Sweep reads and write pairs across both flag edges while logging CPU vector entry.

## Current implementation choice

Use the NTSC flag semantics at each profile’s VBlank line. Let the CPU sample the separately timed PPU /NMI line.
