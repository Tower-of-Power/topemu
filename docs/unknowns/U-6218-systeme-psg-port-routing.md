---
system: arcade
component: "System E dual PSG routing"
question: "What Z80 I/O port addresses and decode logic route writes to the Front PSG vs the Back PSG?"
impact: high
impact_note: "blocks correct 8-channel audio playback"
filed_from: "[Sega System E hardware research](../research/system-e/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6218 — Dual PSG port decode and chip-select routing

## Question

Which Z80 I/O port addresses (and mirrors) write to the Front 315-5124 integrated PSG versus the Back 315-5124 integrated PSG? Are both PSGs addressed via separate port ranges, or selected by a VDP bank/chip-select register sharing `$7E/$7F`? Does writing one PSG ever mirror onto the other?

## Why it matters

System E provides 8 channels (6 tone + 2 noise) across two integrated PSGs. Routing writes to the wrong chip or merging them collapses harmony or silences half the soundtrack.

## What the references say

- **N** (Nicole Express): confirms two 315-5124 chips give 8 total PSG channels (`single-source`).
- **M** (secondary summary of `segae.cpp`): confirms `$7E/$7F` are used for VDP counters/PSG, but pinned `io_map` lines were not inspected during this study (`unknown` for exact Front/Back decode).

## How it could be settled

Inspect pinned `mamedev/mame` `src/mame/sega/segae.cpp` `io_map` and verify chip-select decoding on a System E PCB.

## Current implementation choice

No driver yet. Resolve in Stage 0 before implementing `crates/top-arcade-systeme`.
