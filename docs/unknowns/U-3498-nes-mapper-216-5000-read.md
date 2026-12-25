---
system: nes
component: "iNES mapper `216`"
question: "What hardware drives the read of CPU `$5000` on mapper `216`, and what is the address decode mask of both `$5000` and `$8000–$FFFF`?"
impact: low
impact_note: "returning `$00` at `$5000` matches the reference emulator; the rest of the board is a 4-bit address latch"
filed_from: "[Mapper 216 board specification](../../crates/top-cart/src/nes/tier2/mapper216.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3498 — Read of `$5000` and decode mask on mapper 216

## Question

1. What circuit drives `$00` when software reads CPU `$5000` on mapper `216`,
   and is it mirrored across a wider `$4020–$5FFF` range?
2. Is the write latch decoded across all of `$8000–$FFFF`, and does it ignore
   the data bus on all PCB revisions?

## Why it matters

If a release polls a mirrored address outside exact `$5000`, or checks an
active bit returned by hardware, returning `$00` only at exact `$5000` could
differ from silicon.

## What the references say

- [iNES Mapper 216](https://www.nesdev.org/wiki/INES_Mapper_216): gives no
  register description. `unknown`.
- `Mesen2` (`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`,
  `Core/NES/Mappers/Unlicensed/Mapper216.h:14-29`): decodes writes on
  `$8000–$FFFF` using `addr & 1` (PRG) and `(addr & 0x0E) >> 1` (CHR), and
  returns `0` on reads of exact `$5000`.

## How it could be settled

Trace a mapper `216` PCB and probe CPU reads across `$4020–$5FFF` and writes
across `$8000–$FFFF`.

## Current implementation choice

TopEmu follows `Mesen2`: exact `$5000` reads return `0`, and `$8000–$FFFF`
writes latch address bits `3..0` without bus conflicts.
