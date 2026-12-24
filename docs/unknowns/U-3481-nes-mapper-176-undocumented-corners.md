---
system: nes
component: "Mapper `176`"
question: "How does the solder pad select the outer registers of the `8025` chip, and what do its undocumented settings do?"
impact: medium
impact_note: "some multicarts show their menu only with another pad setting"
filed_from: "[8025 enhanced MMC3 specification](../../crates/top-cart/src/nes/tier2/enhanced_mmc3.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3481 — Undocumented corners of mapper 176

- System — `nes`
- Impact — medium

## Question

1. Must the address bit chosen by the solder pad be 1? An image cannot state the pad setting.
2. What do PRG modes 6 and 7 do, and register numbers `C` to `F` in extended mode?
3. Do the `UNROM` and `CNROM` modes share one latch?
4. Does `$A001` bit 2 of submapper 2 apply before or after the outer CHR bank? Does bit 7 control the
   RAM at `$5000`? What does bit 3 do?
5. Does a console reset change a register?

## Why it matters

A multicart with another pad setting shows no menu. The other points matter to code that uses them.

## What the references say

- The [NESdev wiki page for mapper 176](https://www.nesdev.org/wiki/INES_Mapper_176) (revision `24008`) gives the address masks for the eight pad settings. It calls modes 6 and 7 "never
  used" and bit 3 "unknown". It does not cover the other points. `single-source`.

## How it could be settled

Trace the pad on a cartridge, then write each register with the address bit 0 and 1. Write the other
values and read back the selected banks.

## Current implementation choice

Pad setting 0, where address bit 4 must be 1. Modes 6 and 7 act as mode 0, and register numbers `C` to
`F` select nothing. One latch serves both modes. Bit 2 applies after the outer bank, and bit 7 controls
all of the RAM. A console reset changes nothing.
