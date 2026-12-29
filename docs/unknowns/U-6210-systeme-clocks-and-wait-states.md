---
system: arcade
component: "System E clocks and wait states"
question: "Do all System E PCB revisions derive Z80 and VDP from 10.738635 MHz / 2 and PSG from / 3, and are any bus wait states inserted?"
impact: high
impact_note: "CPU speed, scanline timing, and PSG pitch"
filed_from: "[Sega System E hardware research](../research/system-e/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6210 — Master clock divider, Z80 wait states, and PSG input ratio

## Question

Do all Sega System E PCB revisions derive both the Z80 clock and the dual 315-5124 dot clock from `10.738635 MHz / 2 = 5.3693175 MHz`, derive each integrated PSG input from `10.738635 MHz / 3 = 3.579545 MHz`, and run the Z80 with zero wait states on ROM, RAM, VRAM, and I/O?

## Why it matters

CPU budget per scanline (342 T-states vs retail SMS 228 T-states), field refresh rate (`59.922743 Hz`), PSG musical pitch, and interrupt timing all depend directly on the exact dividers and wait states.

## What the references say

- **M** (secondary summary of `segae.cpp`): cites `5.369317 MHz` for the Z80 and `10.738635 MHz` for the 315-5124 VDPs, though one secondary listing also mentions `10.24 MHz` and `~3.41 MHz` PSG (`single-source`, unverified against pinned source).
- **N** (Nicole Express): notes System E runs a faster Z80 than retail Master System (`single-source`).
- **S** (Sega SMS/GG manuals via `crates/top-vdp/src/sms/`): retail NTSC 315-5124 divides its `10.738635 MHz` input by 2 for dots and by 3 for PSG (`official` for retail chip; inference for System E).
- Secondary summaries occasionally mention "8 MHz Z80B", which may confuse the chip speed rating with the in-circuit clock.

## How it could be settled

Inspect a pinned revision of `mamedev/mame` `src/mame/sega/segae.cpp` and PCB crystal markings across all nine target games. Measure crystal, Z80 `CLK`, `/WAIT`, and PSG pitch on real hardware when available.

## Current implementation choice

No driver yet. Propose `ClockRatio::new(10_738_635, 1)` on `DomainId::Arcade = 28` with Z80 = 2 ticks, VDP dot = 2 ticks, PSG input = 3 ticks, and zero added wait states until confirmed.
