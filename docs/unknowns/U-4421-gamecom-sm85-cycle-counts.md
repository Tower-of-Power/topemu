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
- **What the references say** — The Sharp 1996 data book gives two facts for the sibling parts: a memory access takes two system-clock cycles, and a two-byte register-file move takes four cycles because the next opcode is fetched during execution. It has no table per instruction. The instruction manual of the series was not found. MAME (`sm85ops.h` at commit `43299ee947b3`) has a count per instruction and mode, and calls its counts educated guesses. Its driver notes say that the console runs slower than it should, and that sample playback and a one-second countdown cannot both be right with these counts. For the byte forms through a register pair its comment gives 11 cycles for an absolute address and 15 with an index, while its code does the reverse. It charges no cycles for interrupt entry.
- **How it could be settled** — The SM8500 series instruction manual, or a timer-based test program run on a console.
- **Current implementation choice** — The MAME counts, tagged `single-source (MAME)`. For the pair forms the comment's order is used, because the word forms of the same modes agree with it in both comment and code.
