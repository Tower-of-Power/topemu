---
system: gamecom
component: "SM85CPU timing"
question: "How many system-clock cycles does each SM85CPU instruction and addressing mode take?"
impact: high
impact_note: "sound pitch and every timer-paced loop"
filed_from: "[SM85CPU core](../../crates/top-sm85/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4421 — Cycle count of each SM85CPU instruction

- **Question** — How many system-clock cycles does each SM85CPU instruction and addressing mode take?
- **Why it matters** — Titles play sound by writing samples to a register in timed loops, so a wrong count changes pitch and speed everywhere.
- **What the references say** — The Sharp 1996 data book gives two facts for the sibling parts: a memory access takes two system-clock cycles, and a two-byte register-file move takes four cycles because the next opcode is fetched during execution. It has no table per instruction. The instruction manual of the series was not found.
- **How it could be settled** — The SM8500 series instruction manual, or a research read of the reference emulator, or a timer-based test program run on a console.
- **Current implementation choice** — Every table entry carries `cycles: None`, and `Sm85::step` reports no cost. The machine cannot be paced until this is filled.
