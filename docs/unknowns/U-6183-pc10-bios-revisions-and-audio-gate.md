---
system: arcade
component: "PlayChoice-10 cabinet revisions, SNDMASK, and retained RAM"
question: "How do single-monitor and dual-monitor PC10 boards differ in hardware strapping, what does SNDMASK mute, and is any Z80 system RAM battery-backed?"
impact: medium
impact_note: "single-monitor BIOS support, audio muting, and bookkeeping persistence across power cycles"
filed_from: "[NES-based arcade boards hardware research](../research/nes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6183 — PlayChoice-10 single/dual BIOS revisions, SNDMASK, and retained RAM

## Question

1. Beyond the Z80 BIOS ROM (`8T`), what hardware jumper, DIP bit, or video
   multiplexer latch differs between dual-monitor and single-monitor
   PlayChoice-10 motherboards?
2. Does `SNDMASK` mute only the `RP2A03G` game audio amplifier, or does the
   PlayChoice-10 motherboard also produce any Z80-driven warning beep/chime
   when time is nearly expired?
3. Are either of the Z80 system RAM chips (`8V` `$8000–$87FF` or `8W`
   `$8800–$8FFF`) battery-backed on stock PlayChoice-10 boards to retain
   bookkeeping/coin statistics across power cycles?

## Why it matters

Determining whether single-monitor mode needs a distinct hardware mux vs BIOS
selection alone prevents ad-hoc mode flags. Knowing whether Z80 bookkeeping RAM
is battery-backed determines `NvramDecl` and `SaveSet` persistence under
ADR-0070, and confirming any Z80 chime ensures `AUD1` audio completeness.

## What the references say

Nintendo's PlayChoice-10 service documentation (`S2`) and MAME (`M2`) document
separate dual-monitor and single-monitor BIOS sets and confirm `SNDMASK` gates
NES audio (`consensus`). However, MAME models no separate Z80 sound chip, and
whether `8V`/`8W` SRAM retains bookkeeping across power loss on all `PC10-CPU`
revisions is unsettled (`single-source`).

## How it could be settled

Inspect `PC10-CPU` dual-monitor and single-monitor PCB revisions and schematics
(`S2`) for battery/supercapacitor backup on `8V`/`8W`, audio buzzer/chime
circuits, and single-monitor RGB mux control pins.

## Current implementation choice

No driver yet. Plan exposes dual-monitor and single-monitor cabinet profiles
explicitly via board configuration, gates `RP2A03` audio with `SNDMASK`, and
keeps Z80 RAM volatile unless battery backup is confirmed on `PC10-CPU` PCBs.
