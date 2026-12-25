---
system: nes
component: "AVE Maxi 15, mapper `234`"
question: "How do the `Q` and `q` bits (outer register bits 5 and 4) route PRG and CHR chip selects on the 3-ROM release of mapper `234`?"
impact: low
impact_note: "the 2-ROM 512 KiB/512 KiB release does not populate ROMs 3+4; the early 3-ROM release uses bit 5 to select ROM 3 and bit 4 to disable ROMs 3+4"
filed_from: "[Maxi 15 board specification](../../crates/top-cart/src/nes/tier2/maxi15.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3496 — ROM-pair chip select (`Q` and `q`) on AVE Maxi 15 (mapper 234)

## Question

1. On the 3-ROM release of mapper `234`, how do outer register bits 5 (`Q`) and 4 (`q`) combine with `BBB b` to address PRG and CHR across ROMs 1+2 and ROM 3+4, and what is the expected concatenation order in `.nes` dumps?
2. When `Q = 1` and `q = 1`, do PRG and CHR reads return open bus (and how does a read-triggered latch behave when `/OE` is disabled)?

## Why it matters

Without chip-select routing for `Q` and `q`, dumps with more than 512 KiB of PRG-ROM wrap `BBB b` into the first 512 KiB instead of addressing ROM 3.

## What the references say

- [iNES Mapper 234](https://www.nesdev.org/wiki/INES_Mapper_234): documents bit 5 (`Q`) as switching between ROMs 1+2 and ROMs 3+4, and bit 4 (`q`) as ORed with `/OE` of ROMs 3+4 (intended as `A19`). Does not specify the exact ROM-3 offset layout for partial-size dumps. `single-source`.
- `Mesen2` (`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`, `Core/NES/Mappers/Unlicensed/Mapper234.h:31-42`): ignores `Q` and `q` for bank calculation while keeping bits `5..0` (`0x3F`) in the outer-register lockout mask.

## How it could be settled

Inspect or probe an early 3-ROM Australian Maxi 15 cartridge with a logic analyzer or test read across `Q = 0/1`, `q = 0/1`, and all `BBB b` values.

## Current implementation choice

TopEmu follows `Mesen2`: bits `5..0` (`0x3F`) lock the outer register, and bank calculation uses `BBB b` (wrapped to populated ROM) without switching output enables via `Q`/`q`.
