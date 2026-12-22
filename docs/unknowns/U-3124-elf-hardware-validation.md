---
system: a2600
component: "ELF hardware validation corpus"
question: "Where is the evidence that ELF timing, bus stuffing and the start-up sequence match real hardware, given that no hardware capture is available to the project?"
impact: medium
impact_note: "every timing claim is unconfirmed."
filed_from: "ELF cartridge and Cortex-M core specifications ([`elf.rs`](../../crates/top-a2600/src/cart/elf.rs), [`top-cortexm`](../../crates/top-cortexm/src/lib.rs), issue #1146) on 2026-12-18"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3124 — ELF hardware validation corpus

- System — `a2600`
- Impact — medium
- Source keys and contract — issue #1146 (R-A26-ELF), `crates/top-a2600/src/cart/elf.rs`, `crates/top-cortexm/src/lib.rs`, M-A26 epic #317

## Question

Where is the evidence that ELF timing, bus stuffing and the start-up sequence match real hardware, given that no hardware capture is available to the project?

## Why it matters

Every timing claim in the ELF and Cortex-M headers is single-source or derived. The cartridge will play titles correctly if the deadlines are met, but the late-Arm behaviour is untestable without a capture.

## What the references say

No capture, logic-analyser log or oracle trace was found. The firmware source is official for what the code does, not for the electrical result (`CLEAN-ROOM.md`, vendor source rule). Both emulators assert their own models.

## How it could be settled

The hardware-lab queue: a PlusCart or Uno with a logic analyser on A0..A12 and D0..D7 running the project's own test programs; compare against the traces in the test strategy.

## Current implementation choice

None. The tests derive expectations from the headers (the ELF header, section 10).
