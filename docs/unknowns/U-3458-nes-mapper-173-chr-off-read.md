---
system: nes
component: "TXC `05-00002-010` and `JV001` boards"
question: "What does the PPU read from the pattern tables of an 8 KiB mapper 173 cartridge while the invert latch turns CHR-ROM off?"
impact: low
impact_note: "changes only the picture, on a cartridge that is off for that time"
filed_from: "[TXC and JV001 board specification](../../crates/top-cart/src/nes/tier2/txc.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3458 — Mapper 173: pattern read while CHR-ROM is off

- System — `nes`
- Impact — low

## Question

What does the PPU read from the pattern tables of an 8 KiB mapper 173 cartridge while the invert latch turns CHR-ROM off?

## Why it matters

The byte decides what the screen shows while the chip is off, and what a read through `$2007` returns.

## What the references say

- [INES Mapper 173](https://www.nesdev.org/wiki/INES_Mapper_173) (revision `5274`): the invert latch disables
  the 8 KiB CHR-ROM. It gives no read value. `single-source`.
- [Open bus behavior](https://www.nesdev.org/wiki/Open_bus_behavior) (revision `23814`): the PPU multiplexes
  the video data bus with the low address byte, so an open read usually returns that byte. `single-source`.

## How it could be settled

On the cartridge, set the invert latch and read the pattern tables through `$2007`.

## Current implementation choice

A read returns the low address byte.
