---
system: n64
component: VR4300 CP0
question: "Does an instruction that stalls the pipeline step the `Random` register once, or once per clock?"
impact: low
impact_note: "software that uses `Random` as a noise source; random translation-buffer replacement"
filed_from: "[VR4300 specification](../../crates/top-vr4300/src/lib.rs) (family plan, ticket S0-CPU)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5102 — `Random` register sequence

## What is known

NEC's manual (section 5.4.2, read) says `Random` counts down as each
instruction executes, between 31 and `Wired`, and that a write to `Wired` sets
it to 31. n64-systemtest (commit `196f5421173220eb2f63a7a99c64795dc0ea0698`)
confirms one step per instruction for runs of `NOP`, the return to 31 after the
`Wired` value, and a cycle through all 64 values when `Wired` is above 31.
Neither says what a multiply, a cache miss or another stall does.

## Current code path

`Cp0::step_random` is one step; the execution loop will call it once per
instruction.

## How to settle

A test ROM that reads `Random` around a 64-bit divide, or the reference
emulator's timing notes.
