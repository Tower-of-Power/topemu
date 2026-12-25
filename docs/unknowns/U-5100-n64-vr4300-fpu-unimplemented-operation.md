---
system: n64
component: VR4300 FPU
question: "Which operand classes raise the unimplemented-operation exception on the VR4300, per floating-point instruction? (answered)"
impact: resolved
impact_note: "only a run of the test suite on the finished system remains"
filed_from: "[VR4300 specification](../../crates/top-vr4300/src/lib.rs) (family plan, ticket S0-CPU)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5100 — FPU unimplemented-operation cases

## What is known

Settled. n64-systemtest (commit `196f5421173220eb2f63a7a99c64795dc0ea0698`,
`src/tests/cop1`) checks the cases per instruction and rounding mode on a
console; NEC's manual U10504E, sections 7.2 and 8.2, agrees. Confidence:
hardware-verified, by that suite's author. The rules, in our own words, are in
the header of `crates/top-vr4300/src/fpu.rs`.

## Current code path

`fpu::execute` in `top-vr4300` applies those rules. Unit tests pin results
that the suite states as literals.

## How to settle

Nothing is open. The suite itself runs when the machine can boot it.
