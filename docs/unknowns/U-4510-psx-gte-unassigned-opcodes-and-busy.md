---
system: psx
component: "GTE commands"
question: "What do the 42 unassigned GTE opcodes compute, and what happens to a command or register access issued while a command is still running?"
impact: low
impact_note: "no documented software use; test programs only"
filed_from: "[GTE specification](../../crates/top-gte/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4510 — GTE unassigned opcodes and access while busy

- **Question** — What do the 42 unassigned opcodes compute, and what happens to a command or a register access issued while a command is still running?
- **Why it matters** — Hardware test programs exercise every opcode. No retail use is documented.
- **What the references say** — The community hardware specification lists 22 commands with their durations and says the CPU waits when it touches the engine early (`doc (psx-spx)`). It does not give results for the other opcodes.
- **How it could be settled** — Run every opcode on a console with fixed register contents and dump all 64 registers; compare with the reference emulator.
- **Current implementation choice** — An unassigned opcode leaves every register untouched, FLAG included, and reports zero cycles. The engine has no busy state: the board applies the wait.
