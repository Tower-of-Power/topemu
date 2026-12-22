---
system: a2600
component: "ARM7TDMI multiply"
question: "What value does the C flag take after MULS, MLAS and the long multiplies on ARMv4T, and is it deterministic from the operands?"
impact: low
impact_note: "only code that tests C after a multiply."
filed_from: "the ARM core implementation (issue #418) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1463 — C flag after multiply

- System — `a2600`
- Impact — low
- Source keys and contract — ARM core implementation (`crates/top-arm/src/armv4t.rs`), M-A26 epic #317, issue #418

## Question

What value does the C flag take after MULS, MLAS and the long multiplies on `ARMv4T`, and is it deterministic from the operands?

## Why it matters

The architecture calls C meaningless, but the public vectors hold a value that depends on the operands (about a quarter of the cases leave C set). Software that tests C after a multiply would differ between cores.

## What the references say

The SingleStepTests ARM7TDMI vectors (generated from NanoBoyAdvance, `v1/arm_mul_mla`, `arm_mull_mlal`, `thumb_data_proc`) record C = 1 in about 25 % of the S-bit multiplies with random operands and C = 0 otherwise; no simple function of the operands (bit 31, carry of the 32-bit product, early-termination count) reproduces them. Confidence: single-source, formula unknown.

## How it could be settled

Run the multiplies on hardware (a GBA or an LPC2103 reading CPSR) and fit the carry to the Booth array, or derive it from the third emulator the GBA plan adds.

## Current implementation choice

The core clears C after every flag-setting multiply. The vector test masks C for multiplies and counts no failure for it.
