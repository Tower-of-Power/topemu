---
system: nes
component: "Mapper `77` (cartridge RAM as nametables)"
question: "What does a PPU read at `$3000-$3EFF` return on a mapper 77 cartridge, where no memory answers?"
impact: low
impact_note: "matters only to software that reads the nametable copy at `$3000`"
filed_from: "[Tier-2 board specification](../../crates/top-cart/src/nes/tier2.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3467 — Mapper 77: PPU reads at $3000–$3EFF

- System — `nes`
- Impact — low

## Question

On most cartridges PPU `$3000–$3EFF` shows the nametables again. The decoder of mapper `77` enables no
memory there. Which byte does the PPU read?

## Why it matters

Software that reads or draws from `$3000–$3EFF` would get other data than on a common board. The only
known cartridge is not known to do this.

## What the references say

- [INES Mapper 077](https://www.nesdev.org/wiki/INES_Mapper_077) (revision `24538`) marks
  `$3000–$3FFF` as open bus. It does not give a value. `single-source`.
- [Open bus behavior](https://www.nesdev.org/wiki/Open_bus_behavior) (revision `23814`): the PPU
  multiplexes the video data bus with the low address byte, so an open read usually returns that
  byte. `single-source`.

## How it could be settled

On the cartridge, read `$3000–$3EFF` through `$2007` and compare the bytes with the low address byte
and with the nametables.

## Current implementation choice

A read returns the low address byte. A write has no effect. The palette at `$3F00–$3FFF` is inside the
PPU and works as usual.
