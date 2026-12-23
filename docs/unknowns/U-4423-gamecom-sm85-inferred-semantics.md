---
system: gamecom
component: "SM85CPU semantics"
question: "Which flags does each SM85CPU instruction change, and are the byte orders and edge rules this core assumes correct?"
impact: high
impact_note: "every conditional branch depends on it"
filed_from: "[SM85CPU core](../../crates/top-sm85/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4423 — Flag results and other inferred semantics

- **Question** — Which flags does each SM85CPU instruction change, and are the byte orders and edge rules this core assumes correct?
- **Why it matters** — A wrong flag rule or byte order breaks control flow silently.
- **What the references say** — The Sharp data book defines the eight PS1 bits and gives no per-instruction flag table. It does not state: whether logic operations and moves change flags; the flag formula behind each of the 16 condition names; the base address of a relative branch; the byte order of a word on the stack and of a 16-bit operand; the high byte of the stack address when the pointer is 8 bits; what happens when the register window would pass `00FFh`; the flags of DBNZ, BCLR and BSET.
- **How it could be settled** — A research read of the reference emulator, then instruction tests on a console.
- **Current implementation choice** — Arithmetic sets C, Z, S, V and H from the result, clears D on an add and sets it on a subtract. Logic changes Z and S only. Moves, DBNZ, BCLR and BSET change no flag. Conditions use the usual formulas for their names. A relative offset counts from the next instruction. Words are high byte first on the stack and in operands. An 8-bit stack pointer addresses page zero. The register window is not wrapped. Each choice is marked `inferred` in the code.
