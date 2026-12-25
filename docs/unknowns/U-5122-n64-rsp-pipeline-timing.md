---
system: n64
component: RSP
question: "Which RSP pipeline effects can the main processor observe: the delay of halt and single step, reads of the program counter while running, and DMA started while the core runs?"
impact: medium
impact_note: "synchronisation between the two processors in the Exact profile"
filed_from: "[RSP specification](../../crates/top-rsp/src/lib.rs) (family plan, ticket S0-RSP)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5122 — RSP timing visible to the main processor

## What is known

The N64brew wiki page *Reality Signal Processor/CPU Pipeline* (read
2026-12-24, community documentation) gives the register latencies, the branch
clock, the wait of a store after a load, and the rules for pairs of
instructions, with an example of each.

It does not say whether a branch that is not taken loses a clock, whether an
instruction waits for the earlier write of a register that it only writes,
whether the control registers have a latency, or what the main processor sees
of the pipeline.

## Current code path

`crates/top-rsp/src/timing.rs` follows the page. It assumes that a branch that
is not taken loses no clock, that only reads wait, and that the control
registers have no latency. A halt takes effect between two instructions.
In the machine the core starts at the next RCP clock, and a transfer moves all
its bytes at the end of its time.

## How to settle

A program on the console that reads `DP_CLOCK` around each case. The optional
timing tests of the system test suite cover the main processor's side.
