---
system: nes
component: "Mapper `155` (`MMC1A`)"
question: "What is the state of bits 3 and 4 of the `MMC1A` PRG register at power-on?"
impact: low
impact_note: "matters only to a 256 KiB game that runs from the fixed window before it writes the register"
filed_from: "[MMC1 specification](../../crates/top-cart/src/nes/mmc1.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3460 — MMC1A PRG register at power-on

- System — `nes`
- Impact — low

## Question

On an `MMC1A`, bit 4 of the PRG register (`$E000–$FFFF`) selects what drives PRG A17 in the fixed
window: the fixed-bank logic when it is 0, bit 3 of the same register when it is 1. Which values do
the two bits have when the console is switched on?

## Why it matters

In PRG mode 3 the window at `$C000–$FFFF` holds the reset vector. With bit 4 clear, or with bits 4 and
3 both set, it shows the last bank of a 256 KiB ROM. With bit 4 set and bit 3 clear it shows bank 7.
A 256 KiB game with its reset code only in the last bank would not start in that case. A ROM of
128 KiB or less does not use A17 and is not affected.

## What the references say

- The [NESdev wiki page of the MMC1](https://www.nesdev.org/wiki/MMC1) (revision `24550`) says that
  some tests found every MMC1 to start reliably in the last bank, and that other tests found this to
  be fragile. It does not name the chip revision or give the PRG register. `consensus` only for the
  statement that the last bank is the usual case.
- The [forum topic about the MMC1A fixed bank](https://forums.nesdev.org/viewtopic.php?t=23619)
  measures all register values after a write. It does not cover power-on.

## How it could be settled

On an `MMC1A` cartridge with 256 KiB of PRG-ROM, put a reset vector and a bank number in every 16 KiB
bank, and record the bank at `$C000` over many cold starts, before the first register write.

## Current implementation choice

The register starts at 0 on mapper `155`, so the last bank is at `$C000`. Mapper 1 is unchanged: it
starts with bit 4 set, which disables the PRG-RAM of an `MMC1B`.
