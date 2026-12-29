---
system: arcade
component: "PlayChoice-10 clocks, Z80 NMI, and single-monitor sync"
question: "What crystal drives the PlayChoice-10 Z80 and its periodic NMI, and how does single-monitor hardware synchronize Z80 menu video with RP2C03B?"
impact: high
impact_note: "PlayChoice-10 master tick grid, timer accuracy, and single-monitor video switching"
filed_from: "[NES-based arcade boards hardware research](../research/nes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6180 — PlayChoice-10 Z80 clock source, NMI generator, and single-monitor sync

## Question

1. On the `PC10-CPU` motherboard, is the `4.0 MHz` Z80 clock derived from an
   independent crystal oscillator (e.g., `8.0 MHz` / `16.0 MHz` / `4.0 MHz`
   xtal, asynchronous to the NES `21.477272 MHz` crystal) or divided from a
   shared clock source?
2. What exact divider drives the Z80's periodic NMI (menu video VBlank vs a
   discrete counter), and on single-monitor PlayChoice-10 cabinets, how does
   the RGB switch handle horizontal/vertical sync differences between the Z80
   menu video generator and the `RP2C03B` (`60.098478 Hz`)?

## Why it matters

The Z80 periodic NMI governs PlayChoice-10's coin countdown timer and menu
cadence, while the Z80-to-NES clock ratio determines TopEmu's exact rational
tick grid (`3.78 GHz` LCM assumes exact `4,000,000 Hz` Z80 vs `472,500,000 / 11 Hz`
NES half-master).

## What the references say

MAME (`M2`) clocks the PlayChoice-10 Z80 at `4.0 MHz` (`XTAL(4'000'000)` /
divided crystal) and triggers Z80 NMI on the menu video VBlank at nominal 60 Hz
(`single-source`), while the NES side runs at standard NTSC `21.477272 MHz`
(`consensus` `S2`, `M2`). Exact menu video crystal frequency, NMI pulse width,
and single-monitor sync switch transient behaviour are not confirmed from
board-level logic captures.

## How it could be settled

Read the crystal markings and video sync divider chain directly from the
`PC10-CPU` schematics (`S2`) and measure Z80 CLK, Z80 `/NMI`, and both monitor
VSync periods simultaneously on a running PlayChoice-10 PCB.

## Current implementation choice

No driver yet. Plan uses an exact `3,780,000,000 Hz` (`3.78 GHz`) LCM tick
grid (`945` ticks per `4.0 MHz` Z80 T-state, `88` ticks per NES half-master
tick) and drives Z80 NMI from the menu video VBlank edge until schematic
dividers are verified.
