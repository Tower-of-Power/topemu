---
system: n64
component: RSP
question: "What do reserved scalar and vector opcodes do on the RSP, and how do the vector load and store forms behave for element values outside their documented range?"
impact: medium
impact_note: "some microcodes rely on wrap-around of element indices; test ROMs probe reserved opcodes"
filed_from: "[RSP specification](../../crates/top-rsp/src/lib.rs) (family plan, ticket S0-RSP)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5121 — RSP reserved opcodes and element edge cases

## What is known

The vector unit's opcode map has holes, and the load and store forms take a 4-bit element index that can point past the end of a register. Community documentation covers many of these cases; it was not re-read.

## Current code path

`top-rsp` decodes undocumented opcodes as `Op::Rsvd` or `VectorOp::Rsvd` and executes nothing.

## How to settle

Ticket R-SPEC-RSP re-reads the documentation; the RSP tests of the system test suite decide.
