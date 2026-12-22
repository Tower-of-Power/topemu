---
system: 3do
component: "ARM60 multiply flags"
question: "What exact value does `CPSR.C` take after `MULS` and `MLAS` on ARM60 2-bit Booth silicon?"
impact: low
impact_note: "diagnostic or rare code testing `C` after multiply"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1015 — ARM60 C flag after MULS and MLAS

- System — `3do`
- Impact — low
- Source keys and contract — ARM60 specification (`crates/top-arm/src/armv3.rs` note 2), M-3DO epic #422, issue #436

## Question

What exact value does `CPSR.C` (bit 29) hold after executing `MULS` or `MLAS` on real ARM60 (2-bit Booth multiplier) silicon, and is it deterministic from the operands (`Rm`, `Rs`, `Rn`) and prior `C`?

## Why it matters

The ARM60 datasheet leaves `C` meaningless after flag-setting multiplies, and ARM60's 2-bit Booth hardware differs from the 8-bit Booth multiplier in ARM7TDMI (U-1463). Any diagnostic ROM or rare title that inspects `C` after `MULS`/`MLAS` without setting it first would observe the silicon carry residue.

## What the references say

- Zarlink ARM60 Data Sheet (`DS3553` Issue 4.2, §4.6.2 p.35): `N` and `Z` reflect the 32-bit result, `V` is unaffected, and `C` is set to a meaningless value. Confidence: `official`.
- Opera libretro (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_arm.c:1710-1711`) and MAME (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/devices/cpu/arm7/arm7ops.cpp:1329-1332`): both leave `C` unchanged. Confidence: `consensus` (emulator simplification).

## How it could be settled

Run a self-measuring 3DO homebrew CD-R probe on an FZ-1 (`DA86C06020XV`) and GoldStar GDO-101M (`P60ARMCP`) executing `MULS` and `MLAS` across edge-case `Rm`/`Rs`/`Rn` pairs with `C` pre-set to 0 and 1, logging the resulting `CPSR` via `MRS`.

## Current implementation choice

Not yet implemented (spec only; I-ARM60 #582). The baseline contract leaves `C` unchanged on `MULS`/`MLAS` (matching Opera and MAME consensus) and masks `CPSR.C` when cross-checking against `SingleStepTests/ARM7TDMI` `arm_mul_mla`.
