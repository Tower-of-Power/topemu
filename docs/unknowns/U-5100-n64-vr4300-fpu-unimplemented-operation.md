---
system: n64
component: VR4300 FPU
question: "Which operand classes raise the unimplemented-operation exception on the VR4300, per floating-point instruction?"
impact: high
impact_note: "arithmetic on denormals and NaNs must trap exactly as hardware does, or software handlers never run"
filed_from: "[VR4300 specification](../../crates/top-vr4300/src/lib.rs) (family plan, ticket S0-CPU)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5100 — FPU unimplemented-operation cases

## What is known

NEC's manual (recalled) says the floating-point unit raises the unimplemented-operation exception for inputs or results it does not handle itself: denormal operands, most NaN operands, some underflows, and conversions out of range. The exact list per instruction and per rounding mode was not re-read.

## Current code path

No floating-point execution exists yet. `top-vr4300` only decodes the instructions.

## How to settle

Ticket R-SPEC-FPU re-reads the manual's chapters on the floating-point unit and its exceptions. The hardware-verified system test suite named in the research note covers these cases and decides where the manual is unclear.
