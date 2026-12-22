---
system: snes
component: "HG51B169 opcode, arithmetic and stack edge cases"
question: "Which reserved encodings, width-boundary flags and return-stack rules are implemented on silicon?"
impact: medium
impact_note: "affects instruction results and branching."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3033 — HG51B169 opcode, arithmetic and stack edge cases

- System — `snes`
- Impact — medium
- Source keys and contract — [Cx4 specification](../../crates/top-core/src/snes/chips/cx4.rs), behaviour 1, 2 and 4, S-SNES-CX4 #913, M-SNES epic #651

## Question

Which spare opcode bits are decoded, and how do shifted arithmetic, barrel counts at the word width and return-stack wrap behave in silicon?

## Why it matters

Flag differences change conditional jumps and skips, and a reserved encoding can modify the apparent state of unrelated registers.

## What the references say

Mesen2 models $F800 as inert, keeps A at shift count 24 and uses a circular return stack (`Cx4.Instructions.cpp:17–99,261–365,476–545`). ares clears several registers for $F800, performs shifts at 24 and shifts the stack entries on calls and returns (`instruction.cpp:622–625`, `instructions.cpp:1–95,143–148`). The sources also differ on far-jump bit 8, the source selector of the page-buffer load and widening of pre-shifted operands.

## How it could be settled

Assemble one probe per spare-bit variation and export flag and register signatures using a taken-branch matrix. Exercise both far-indicator bits, positive and negative width boundaries and more than eight nested calls with distinct return addresses.

## Current implementation choice

Use the Mesen2 behavior in notes 1, 2 and 4 for each divergence. These fixture signatures document the reference model pending measurements.
