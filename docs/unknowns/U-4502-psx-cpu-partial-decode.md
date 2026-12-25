---
system: psx
component: "CPU instruction decode"
question: "Which encodings outside MIPS I does the core execute as something else instead of raising reserved instruction?"
impact: medium
impact_note: "CPU test suites; code that relies on a trap"
filed_from: "[CPU specification](../../crates/top-r3000/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4502 — Partially decoded and coprocessor encodings

- **Question** — The exact behaviour of: the opcode-1 group for target fields other than the four documented ones; the control-move forms of coprocessor 0 and the unassigned move forms of coprocessor 2; the load and store forms of coprocessors 0, 1 and 3; coprocessor 1 and 3 instructions when their usable bit is set; and whether a move to coprocessor 2 is visible to a read in the very next instruction.
- **Why it matters** — Test suites cover these encodings, and a trap taken or not taken changes program flow.
- **What the references say** — The community specification documents the partial decode of the opcode-1 group (`doc`). For the other cases it gives observations that are not complete.
- **How it could be settled** — Published hardware test programs for the CPU already print results for most of these; their expected output is evidence.
- **Current implementation choice** — The opcode-1 group follows the documented partial decode. Coprocessor 0 and 2 forms outside the implemented set raise reserved instruction. Every coprocessor 1 and 3 instruction, and the branch, load and store forms of coprocessor 0, raise coprocessor unusable. Coprocessor-2 moves take effect at once.
