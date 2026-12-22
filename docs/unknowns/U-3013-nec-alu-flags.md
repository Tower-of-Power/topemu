---
system: snes
component: "NEC carry input and auxiliary flag edge cases"
question: "Which carry/borrow and S1/OV1 values survive boundary arithmetic and logical operations on silicon?"
impact: medium
impact_note: "Flag-controlled branches and SGN can expose differences even when the 16-bit arithmetic result agrees."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3013 — NEC carry input and auxiliary flag edge cases

- System — `snes`
- Impact — medium
- Source keys and contract — [S-SNES-NEC](../../crates/top-core/src/snes/chips/nec_dsp.rs), #908, M-SNES D1/D6 (#651)

## Question

Which carry/borrow and S1/OV1 values survive boundary arithmetic and logical operations on silicon?

## Why it matters

Flag-controlled branches and SGN can expose differences even when the 16-bit arithmetic result agrees.

## What the references say

**Consensus (Mesen2 and ares)** counts input carry or borrow on
ADC/SBB when the final result equals the starting accumulator
(`Core/SNES/Coprocessors/DSP/NecDsp.cpp:316–392` and
`ares/component/processor/upd96050/instructions.cpp:62–125`).
bsnes v115 and MAME 0.289 derive C from the comparison with the wrapped
result, so they differ for a right operand of $FFFF with input C set
(`bsnes/processor/upd96050/instructions.cpp:99–115`,
`src/devices/cpu/upd7725/upd7725.cpp:429–440`).
NEC documents the auxiliary flags' use after successive arithmetic
but leaves S1 unspecified after non-arithmetic operations.

## How it could be settled

Use one microprogram per case to return flags through conditional
branches, with both operand signs, input carry, repeated overflow and
non-arithmetic flag resets. Check the same probes on both parts.

## Current implementation choice

Use the pinned Mesen2 flag transitions and test the ADC/SBB boundary explicitly.
