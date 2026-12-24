---
system: nes
component: "Sachen `SA8259A` and `74LS374N`"
question: "What do the Sachen registers hold at power-on and after a console reset, and what do their write-only ports return on a read?"
impact: low
impact_note: "only software that starts in a bank other than 0, or that reads the ports, can see it"
filed_from: "[Sachen board specification](../../crates/top-cart/src/nes/tier2/sachen.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3487 — Power-on state and undocumented reads of the Sachen register chips

## Question

1. Which values do the index and the eight registers hold at power-on? Does a loss of `M2` during a
   console reset clear them?
2. What does the CPU read at `$4100` on both chips, and at `$4101` on the `SA8259A`?

## Why it matters

The PRG-ROM bank covers all of `$8000-$FFFF`, so the reset vector comes from the bank that is
selected at power-on. A program that checks for the chip could read the ports.

## What the references say

- [Sachen 8259](https://www.nesdev.org/wiki/Sachen_8259) (revision `23709`) and [iNES Mapper 137](https://www.nesdev.org/wiki/INES_Mapper_137) (revision `20417`) describe writes only. They say nothing about power-on, reset or reads. `unknown`.
- The [`SA8259A` pinout](https://www.nesdev.org/wiki/Sachen_SA8259A_pinout) shows `R/W` as an input and the three data pins as inputs. The [`74LS374N` pinout](https://www.nesdev.org/wiki/Sachen_74LS374N_pinout) (revision `11127`) shows its data pins as bidirectional. This supports a read-back on the second chip only. `single-source`.
- [iNES Mapper 243](https://www.nesdev.org/wiki/INES_Mapper_243) (revision `5861`) and [iNES Mapper 150](https://www.nesdev.org/wiki/INES_Mapper_150) (revision `5081`) document the read of `$4101` on the `74LS374N`. They do not describe `$4100`. `single-source`.
- Two emulators start every register at 0 (`ref: mesen2@b9fa69ddc6d0a331fb103fdb5eef6904305703c2:Core/NES/Mappers/Sachen/Sachen8259.h:27-33`, `ref: libretro-fceumm@fb919fb6fa881aaa6279b765d480220579e5c606:src/boards/sachen.c:80-90`). For the `74LS374N`, the second one also clears the registers on a console reset (`ref: libretro-fceumm@fb919fb6fa881aaa6279b765d480220579e5c606:src/boards/sachen.c:306-311`).

## How it could be settled

Dump the first bank that answers after many cold starts and after resets of different lengths. Read
both ports with different values on the data bus before the read.

## Current implementation choice

All registers start at 0, and a console reset changes nothing
(`crates/top-cart/src/nes/tier2/sachen.rs:98-99`). Only `$4101` of the `74LS374N` drives `D2-D0`; every
other port read is open bus (`crates/top-cart/src/nes/tier2/sachen.rs:169-173`).
