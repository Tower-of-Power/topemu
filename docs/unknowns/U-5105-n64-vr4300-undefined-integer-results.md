---
system: n64
component: VR4300 integer unit
question: "What do 32-bit operations other than `SRA` give on the VR4300 for operands that are not sign-extended?"
impact: low
impact_note: "software that does this by accident depends on what the silicon does; no title is known to"
filed_from: "[VR4300 integer instructions](../../crates/top-vr4300/src/alu.rs) (family plan, tickets CPU-01 to CPU-03)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5105 — VR4300 integer results the manual leaves undefined

## What is known

Settled by n64-systemtest (commit `196f5421173220eb2f63a7a99c64795dc0ea0698`):
a divide by zero puts the dividend in `HI` and all ones in `LO` (1 for a signed
divide of a negative dividend); the most negative value divided by -1 gives
itself with remainder 0; `SRA` shifts the full 64-bit register and sign-extends
the low word of the result.

Open: `SRAV`, the 32-bit divides and multiplies, and the trapping adds, when
the upper half of an operand is not the copy of bit 31. NEC's manual calls
these results undefined.

## Current code path

`top_vr4300::alu` uses the `SRA` rule for `SRAV` and reads only the low half of
the operands in every other case. Neither is asserted as hardware behaviour.

## How to settle

Hardware tests with such operands. The suite above does not include them.
