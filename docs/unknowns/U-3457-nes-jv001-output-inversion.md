---
system: nes
component: "TXC `05-00002-010` and `JV001` boards"
question: "Does the invert latch of the `JV001` also invert its output `Q4`?"
impact: low
impact_note: "selects the 32 KiB PRG-ROM bank of a 64 KiB mapper 136 cartridge"
filed_from: "[TXC and JV001 board specification](../../crates/top-cart/src/nes/tier2/txc.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3457 — JV001: inversion of output Q4

- System — `nes`
- Impact — low

## Question

Does the invert latch of the `JV001` also invert its output `Q4`?

## Why it matters

Mapper `136` connects `Q4` to PRG-ROM A15. If the chip inverts that output, a 64 KiB cartridge selects the
other bank while the invert latch is set.

## What the references say

- [INES Mapper 136](https://www.nesdev.org/wiki/INES_Mapper_136) (revision `21611`): the banking write copies
  the register to the output, with no inversion. `single-source`.
- [TXC 05-00002-010 pinout](https://www.nesdev.org/wiki/TXC_05-00002-010_pinout) (revision `11652`): on that
  similar chip `Q4` is bit 4 XOR the invert latch. `single-source`.

## How it could be settled

On a `JV001`, load bit 4, set the invert latch, write to `$8000` and measure `Q4`.

## Current implementation choice

`Q4` is bit 4 of the register without inversion, as the page of mapper `136` says.
