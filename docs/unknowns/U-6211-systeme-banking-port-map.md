---
system: arcade
component: "System E banking port map"
question: "What are the exact Z80 I/O port addresses, decode masks, bitfields, and power-on latch values for ROM and dual-VDP VRAM bankswitching?"
impact: high
impact_note: "blocks booting any System E software"
filed_from: "[Sega System E hardware research](../research/system-e/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6211 — ROM and VRAM bankswitching port map

## Question

What exact Z80 I/O port addresses, decode masks, bit assignments, ROM page sizes/windows, VRAM display-vs-CPU bank bits, and power-on/reset latch values control bankswitching on Sega System E?

## Why it matters

System E has no retail SMS `$3E` memory-control port or cartridge `$FFFC–$FFFF` mapper assumption; games cannot execute banked code or populate the 64 KiB dual-VDP VRAM without the exact board-level bank registers.

## What the references say

- **N** (Nicole Express): reports 64 KiB total VRAM (32 KiB per 315-5124, two 16 KiB banks each) with Z80 bankswitching selecting between display and CPU-accessible banks, and unused banks usable as extra CPU RAM (`single-source`).
- **M** (secondary summary of `segae.cpp`): confirms port-mapped ROM and VRAM banking, but pinned lines of `segae.cpp` were not inspected during this study (`unknown` for exact hex addresses, masks, and bit polarity).

## How it could be settled

Read pinned `mamedev/mame` `src/mame/sega/segae.cpp` (`io_map`, `main_map`, and banking write handlers) and corroborate against System E PCB PAL/TTL logic tracing and ROM disassembly.

## Current implementation choice

No driver yet. Do not guess port addresses or bitfields; resolve in Stage 0 before implementing `crates/top-arcade-systeme`.
