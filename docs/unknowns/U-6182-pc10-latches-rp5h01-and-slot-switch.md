---
system: arcade
component: "PlayChoice-10 74LS259 latches, RP5H01 PROM, and NESRST"
question: "What are the power-on states of the Z80 74LS259 latches, exact RP5H01 clock/reset edge semantics, and whether NESRST resets RP2C03B alongside RP2A03?"
impact: high
impact_note: "PlayChoice-10 BIOS boot, cartridge slot authentication, and live game switching"
filed_from: "[NES-based arcade boards hardware research](../research/nes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6182 — PlayChoice-10 latches, RP5H01 edge timing, and slot-switch reset

## Question

1. What are the exact power-on/reset states and Z80 I/O decode addresses of all
   `74LS259` addressable latch outputs (`NMIEN`, `DISPMASK`, `SNDMASK`,
   `NESRST`, `CSEL0..3`, `RP5H01` `CE`/`CLK`/`RST`/`TEST`, coin counters,
   lamps)?
2. On the Ricoh `RP5H01` serial security PROM, does the internal 5-bit/6-bit
   address counter advance on the rising or falling edge of `CLK`, how does
   `TEST` alter `COUNTER_OUT` vs `DATA`, and how does the board gate `INST-ROM`
   reads at `$C000–$DFFF`?
3. When the Z80 asserts and releases `NESRST` during a game switch (`CSEL0..3`),
   does `NESRST` reset both `RP2A03G` and `RP2C03B` (like `NES-001`), or
   `RP2A03G` alone (like Famicom/`NES-101`)?

## Why it matters

PlayChoice-10 BIOS refuses to list any slot whose `RP5H01` check fails.
Furthermore, whether `RP2C03B` resets on slot change determines PPU warm-up
gating (`~29,658` CPU cycles) and palette/scroll state whenever a player
switches cartridges mid-session.

## What the references say

MAME (`M2`: `playch10.cpp`, `rp5h01.cpp`) and NESdev (`N7`) agree (`consensus`)
on the overall `RP5H01` 64-bit serial authentication mechanism and `INST-ROM`
selection at `$C000–$DFFF` / `/IDSEL` at `$E000–$EFFF`. Exact `RP5H01`
clock-edge polarity, `TEST`-pin behaviour, and `NESRST` routing to `RP2C03B`
pin 22 are `single-source` in `M2` and need verification against `S2`.

## How it could be settled

Verify the `74LS259` latch map and `NESRST` net in the `PC10-CPU` schematics
(`S2`), and probe a physical `RP5H01` chip's `CLK`, `RST`, `TEST`, `DATA`,
and `COUNTER_OUT` pins on a logic analyser.

## Current implementation choice

No driver yet. Plan follows the documented `M2`/`S2` latch assignments and
models `NESRST` resetting both `RP2A03G` and `RP2C03B` (matching `NES-001`
reset semantics) until schematic pin-22 wiring is confirmed.
