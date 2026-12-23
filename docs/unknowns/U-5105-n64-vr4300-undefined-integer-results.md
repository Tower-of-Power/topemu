---
system: n64
component: VR4300 integer unit
question: "What do divide by zero, the overflowing signed divide, and 32-bit operations on operands that are not sign-extended produce on the VR4300?"
impact: medium
impact_note: "the manual calls these results undefined, but software written by accident depends on what the silicon does; test ROMs check them"
filed_from: "[VR4300 integer instructions](../../crates/top-vr4300/src/alu.rs) (family plan, tickets CPU-01 to CPU-03)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5105 — VR4300 integer results the manual leaves undefined

## What is known

NEC's manual (recalled, not re-read) defines the integer instructions for
well-formed inputs and calls three cases undefined:

1. The quotient and remainder of a divide by zero.
2. The signed divide of the most negative value by -1.
3. The result of a 32-bit operation whose operand is not the sign extension
   of a 32-bit value.

The silicon produces a definite value in each case.

## Current code path

`top_vr4300::alu` leaves `HI` and `LO` unchanged on a divide by zero, uses
wrapping division for case 2, and reads the low half of the operands for
case 3 (the arithmetic right shifts included). None of these is asserted as
hardware behaviour.

## How to settle

The hardware-verified system test suite named in
`docs/research/n64/hardware.md` (section 5) covers the processor's integer
unit. Read its documentation and expected results, then the reference
emulator through a research thread, and replace the three placeholders.
