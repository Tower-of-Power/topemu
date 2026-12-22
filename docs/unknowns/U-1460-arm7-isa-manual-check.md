---
system: a2600
component: "ARM7TDMI ISA and cycles"
question: "Do the cycle table, the multiplier operand used for Thumb MUL early termination, and the empty-list block-transfer statements in the ARM header match the ARM7TDMI manuals read first-hand?"
impact: medium
impact_note: "every ARM call total and so every stall duration rests on the table."
filed_from: "ARM specification ([`top-arm`](../../crates/top-arm/src/lib.rs), issue #416) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1460 — ARM7TDMI statements to verify first-hand

- System — `a2600`
- Impact — medium
- Source keys and contract — ARM specification (`crates/top-arm/src/armv4t.rs`), M-A26 epic #317, issue #416

## Question

Do the cycle table, the multiplier operand used for Thumb MUL early termination, and the empty-list block-transfer statements in the ARM header match the ARM7TDMI manuals read first-hand?

## Why it matters

A wrong early-termination operand or a wrong I-cycle count shifts the stall length of every math-heavy cartridge kernel; an empty-list LDM or STM would change program state.

## What the references say

The ARM manuals (DDI 0234B, DDI 0029G, DDI 0100) could not be fetched in the research session, so the table is recalled from them. It agrees with every Thumb sequence in Stella `Thumbulator.cxx:1923-1958,2281-2312,2350-2480` and Gopher2600 `thumb.go:213-221,774-800,1054,1119,1569-1601,1661-1686`. Both references take the early-termination operand from the source register of Thumb `MUL Rd, Rm`, while the architectural mapping `MULS Rd, Rm, Rd` makes it the old Rd. Confidence: official (recalled) for the table, consensus for the source-register choice.

## How it could be settled

Read the three manuals and correct the table. Cross-check with the ARM7TDMI vectors of M-GBA P0b (#461) when they carry bus cycles (U-1469). A hardware timer loop of MUL with known operands on a Melody settles the operand.

## Current implementation choice

The table of the ARM header; Thumb MUL uses the source register, as both references do.
