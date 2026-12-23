---
system: nes
component: "Mapper `185` (`CNROM` with CHR-ROM disable)"
question: "What does a pattern-table read return while the chip select inputs disable the CHR-ROM of a mapper 185 cartridge?"
impact: low
impact_note: "copy protection checks at boot; every documented check passes with the current choice"
filed_from: "[Tier-2 board specification](../../crates/top-cart/src/nes/tier2.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3456 — CNROM pattern-table read while CHR-ROM is disabled

- System — `nes`
- Impact — low

## Question

On mapper `185` the bank latch drives two chip select inputs of the CHR-ROM. With the wrong value the
ROM leaves the PPU data bus open. Which byte does the PPU then read, and does it depend on the
cartridge?

## Why it matters

The programs on these boards read the pattern tables with the CHR-ROM disabled and stop if the
result equals the ROM content. One of them compares with `$00`, so a constant `$00` fails.

## What the references say

- [CNROM](https://www.nesdev.org/wiki/CNROM) (revision `24797`): in theory the low byte of the
  address, but real results vary. One board has a 10 kΩ pull-up resistor on `D0` of the CHR-ROM, and
  its program relies on a value other than `$00` at PPU `$0000`. The page lists the address and the
  forbidden value of each known check. `single-source`.
- [Open bus behavior](https://www.nesdev.org/wiki/Open_bus_behavior) (revision `23814`): the PPU
  multiplexes the video data bus with the low address byte, so an open read usually returns that
  byte. `single-source`.
- [NES 2.0 submappers](https://www.nesdev.org/wiki/NES_2.0_submappers) (revision `24451`): a heuristic
  for an unknown enable value returns `$FF`. This is advice for emulators, not a measurement.

## How it could be settled

On several cartridges, load a disabling value, read all of `$0000–$1FFF` through `$2007` and compare
the bytes with the low address byte. Record whether the board has a pull-up on `D0`. Repeat on more
than one console revision.

## Current implementation choice

A read returns the low address byte with bit `0` set, on every cartridge. This follows the
multiplexed bus and the documented pull-up. It differs from the forbidden value in every check that
the CNROM page lists.
