---
system: nes
component: "Nanjing NJ-YUYIN0106 (mapper 163.1)"
question: "How is the ADPCM chip of mapper 163.1 connected to the CPU and to the ROM?"
impact: low
impact_note: "one cartridge and its revisions do not load"
filed_from: "[Waixing and Nanjing boards](../../crates/top-cart/src/nes/tier2/waixing.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3923 — ADPCM chip of Nanjing NJ-YUYIN0106

## Question

At which addresses does the CPU command the ADPCM chip and read its state? What is its clock, and
how is its output mixed with the console?

## Why it matters

The banks and the save RAM are the same as on mapper 163.0. The speech is the only reason for the
submapper, and its control registers can share addresses with the bank registers.

## What the references say

- The [NESdev page of mapper 163](https://www.nesdev.org/wiki/INES_Mapper_163) says that this
  variant has the same ADPCM chip as mapper 419 (single-source). It gives no address for the chip
  on this board.
- The [page of mapper 419](https://www.nesdev.org/wiki/NES_2.0_Mapper_419) describes the commands
  and the sample format of that chip. The CPU sends the data in halves through ports of the VT03
  console chip, which a cartridge in a standard console does not have (single-source).
- The [NES 2.0
  database](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml)
  lists 2 MiB PRG-ROM, 8 KiB battery RAM and 8 KiB CHR-RAM (header evidence only).

## How it could be settled

Trace the select and data lines of the speech chip on an NJ-YUYIN0106 board. Record the bus while
the game speaks.

## Current implementation choice

The loader refuses submapper 1 and names the board. A program that polls the chip for the end of a
phrase could wait for ever on a silent stub, and the address of that stub is not known.
