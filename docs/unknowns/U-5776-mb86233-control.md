---
system: arcade
component: "Fujitsu MB86233 control and arithmetic modes"
question: "Which fixed-point formats, control flags and interrupt mechanisms exist on the MB86233?"
impact: high
filed_from: "[MB86233 specification](../../crates/top-mb86233/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5776 — MB86233 control and arithmetic modes

## Question

Which fixed-point formats, control flags and interrupt mechanisms exist on the MB86233?
Which register views and instruction combinations are legal outside the observed subset?

## Why it matters

A misdecoded control word can suppress an interrupt or change the arithmetic format
for all following instructions. The neighbouring parts have different register sets.

## What the references say

Single-source, [MB86233 references 3–6](../../crates/top-mb86233/src/lib.rs).
The execution evidence describes floating mode, a possible interrupt at vector 4
and a mask, without establishing the interrupt source, saved context or fixed-point
datapath. Some named selectors have no observed read operation. The flag lists in
the control group, shifts above 31 and some parallel ALU combinations lack semantics.

## How it could be settled

Identify an MB86233 programming manual or run a synthetic program on an isolated
part. Sweep mode and shift values with a known operand. Trace register transfers,
the return stack and external writes before and after each interrupt pin changes,
with individual mask bits set and cleared.

## Current implementation choice

Keep the mode and mask as written. Execute the evidenced register views, integer
operations and floating-mode arithmetic. Report unsupported combinations with the
instruction, PC and mode before touching any operand. No interrupt source is assumed.
