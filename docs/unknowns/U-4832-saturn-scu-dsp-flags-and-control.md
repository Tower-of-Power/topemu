---
system: saturn
component: "SCU DSP"
question: "What are the flag results of each SCU DSP ALU operation, what do undefined instruction words do, and what does a control-port write do while a program runs?"
impact: medium
impact_note: "titles that use the DSP for geometry or decompression"
filed_from: "[SCU DSP](../../crates/top-scu/src/dsp.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4832 — SCU DSP flag rules, undefined words and control-port writes

- **Question** — For each ALU operation, which of S, Z, C and V change and from which bits of the 48-bit result? What does a word of class 01, an undefined ALU code or an undefined destination do? What do the pause, step and load bits do while the program is executing?
- **Why it matters** — A DSP program that tests a flag after a shift or a 48-bit add takes the wrong branch if the rule is wrong.
- **What the references say** — The SCU User's Manual tabulates the instruction formats and names the flags. A later technical bulletin corrects several entries. Neither covers undefined words (official for the formats, unknown for the rest). The instruction field layout of the crate is confirmed against the manual's figures. The manual states that reading the control port clears V and E.
- **How it could be settled** — Single-step vectors compared with the reference emulator; then a console program that runs each operation on chosen operands and stores the control port.
- **Current implementation choice** — The interpreter runs the documented rules; for the open cases it follows the list "This model's choices" in the header of `crates/top-scu/src/exec.rs`. Undefined words do nothing. A control-port read clears V and E.
