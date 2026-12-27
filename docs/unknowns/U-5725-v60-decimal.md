---
system: arcade
component: NEC V60 / V70
question: "Which decimal patterns are legal and how does the CPU report malformed decimal digits or zones?"
impact: medium
impact_note: "Software may branch on the flags or rely on an exception before updating a timer or score."
filed_from: "[V60 specification](../../crates/top-v60/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5725 — V60 decimal operands

## Question

What does a nonzero arithmetic pattern select? Which bits of a register
pattern affect arithmetic and conversion? For invalid digits or mismatched
zones, which accesses, flag changes and exception frame are visible?

## Why it matters

The CPU shares CY and Z across a chain of decimal operations. A guessed
result on one invalid pair can affect every subsequent pair.

## What the references say

Single-source. The [pinned instruction reference](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/cpu/v60/op7a.hxx#L805-L965)
associates the Rad Mobile timer with this instruction group. It describes
two-digit operations and zoned conversions but diagnoses unusual arithmetic
patterns and malformed zoned input without establishing the silicon response.

## How it could be settled

Compare the NEC programming manual with a synthetic program on each part.
Vary one digit, zone or pattern bit at a time, capturing PSW, the destination,
the bus accesses and any exception stack before resuming. Include a byte
write to a pattern register with nonzero upper bits. Check the single-source
flag rules on a carry or borrow leaving two zero digits, including Z, S and OV.

## Current implementation choice

Accept packed digits 0 through 9 with arithmetic pattern zero. For conversion,
accept a byte with a zero low nibble as the zone and check both input zones
when packing. Check the full pattern register, including bits left over
from an earlier write. Stop unsupported cases before changing flags or
writing the destination. Operand reads and address register updates that
already took place stand. No decimal fault vector is assumed.
