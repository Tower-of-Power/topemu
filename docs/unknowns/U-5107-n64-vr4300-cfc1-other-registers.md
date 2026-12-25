---
system: n64
component: VR4300 FPU
question: "What does `CFC1` return for a control register other than 0 and 31?"
impact: low
impact_note: "only registers 0 and 31 exist; no released software is known to read another"
filed_from: "[VR4300 specification](../../crates/top-vr4300/src/lib.rs) (family plan, ticket CPU-16)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5107 — `CFC1` of a control register that does not exist

## What is known

NEC's manual (section 7.2) defines `FCR0` and `FCR31` only. The authors of
n64-systemtest (commit `196f5421173220eb2f63a7a99c64795dc0ea0698`,
`src/tests/cop1/mod.rs`) note that register 1 gives values that look random
and seem to contain the previous contents of the destination register. They
wrote no test for it and did not try registers 2 to 30.

## Current code path

`fpu::execute` in `top-vr4300` returns zero. `CTC1` to such a register does
nothing.

## How to settle

A hardware test that varies the register number and the value in the
destination register before the instruction.
