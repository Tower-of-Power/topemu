---
system: n64
component: RSP
question: "What do the reserved scalar opcodes do on the RSP?"
impact: low
impact_note: "no known microcode uses them; test ROMs may"
filed_from: "[RSP specification](../../crates/top-rsp/src/lib.rs) (family plan, ticket S0-RSP)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5121 — RSP reserved scalar opcodes

## What is known

The vector half is settled by n64-systemtest (commit
`196f5421173220eb2f63a7a99c64795dc0ea0698`,
`src/tests/rsp/op_vector_arithmetic.rs`): every opcode without a function
writes the sum of its operands to the low slice of the accumulator and zero
to the destination, and leaves the flags; opcodes 55 and 63 do nothing.
Confidence: hardware-verified, by that suite's author.

The same suite settles every element value of the vector loads and stores
(`op_vector_loads.rs`, `op_vector_stores.rs`); module `transfer` of
`top-rsp` states the rules. No source read so far says what the reserved
scalar opcodes do, nor the load and store forms 12 to 31.

## Current code path

`top-rsp` executes the reserved vector opcodes as described. It decodes the
reserved scalar opcodes as `Op::Rsvd` and executes nothing for them.

## How to settle

A hardware test that runs each opcode between two register dumps.
