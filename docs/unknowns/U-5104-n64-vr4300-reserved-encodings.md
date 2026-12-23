---
system: n64
component: VR4300
question: "What does the VR4300 do for coprocessor 2 encodings, coprocessor 1 branches with non-zero upper condition bits, and reads of reserved CP0 registers?"
impact: low
impact_note: "test ROMs probe these; no retail title is known to depend on them"
filed_from: "[VR4300 specification](../../crates/top-vr4300/src/lib.rs) (family plan, ticket S0-CPU)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5104 — VR4300 reserved encodings

## What is known

NEC's manual (recalled, not re-read) describes no coprocessor 2 unit, gives the
coprocessor 1 branch encodings with bits 20..18 zero, and marks CP0 registers
7, 21 to 25 and 31 as reserved. The documentation read while the skeleton was
written does not say what the hardware does in three cases:

1. A coprocessor 2 move or load/store while `Status.CU2` is set (with it
   clear, the coprocessor-unusable exception is the documented result).
2. A coprocessor 1 branch word whose bits 20..18 are not zero.
3. A read of a reserved CP0 register.

## Current code path

`top-vr4300` decodes case 1 as `Op::Cop2` and case 2 as `Op::Rsvd`, and
`Cp0::read` returns zero for case 3. None of these is asserted as hardware
behaviour.

## How to settle

The hardware-verified system test suite named in
`docs/research/n64/hardware.md` (section 5) covers CP0 and coprocessor
behaviour. Read its documentation and results, then the reference emulator's
behaviour through a research thread, and record the outcome here.
