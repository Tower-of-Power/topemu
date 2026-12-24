---
system: odyssey2
component: "Intel 8048 (MCS-48)"
question: "What do the 26 opcodes without a documented instruction do on an NMOS 8048?"
impact: low
impact_note: "only a program that executes data or relies on an undocumented code is affected"
filed_from: "[MCS-48 specification](../../crates/top-mcs48/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4199 — Undefined opcodes of the NMOS 8048

- **Question** — What do the 26 opcodes without a documented instruction do on an NMOS 8048?
- **Why it matters** — The Odyssey² library was written with Intel's assembler, so no title is expected to use these codes on purpose. A program that runs into data would behave differently.
- **What the references say** — The Intel MCS-48 user's manual (1976 and 1978 editions, chapter 4) defines 230 codes on the 8048 and says nothing about the other 26: `01 06 0B 22 33 38 3B 63 66 73 82 87 8B 9B A2 A6 B7 C0 C1 C2 C3 D6 E0 E1 E2 F3` (`official` for the list, by absence). A keyword search of the manual and of a later compilation found no statement. Other family members assign some of these codes; which ones was not verified from documentation. [MAME's processor source](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/cpu/mcs48/mcs48.cpp) treats them as one-cycle instructions without effect.
- **How it could be settled** — Run each code on an NMOS 8048 with known register contents and compare registers, RAM, flags, ports and cycle count. A reference emulator's choice is a second source.
- **Current implementation choice** — `top-mcs48` executes each as a one-cycle instruction without effect and names it `Undefined` in the decode table, so a debugger can report it.
