---
system: gamecom
component: "SM85CPU decode"
question: "What are the operand layouts of the SM85CPU opcode forms that the community notes leave unfinished?"
impact: high
impact_note: "bit instructions and indirect jumps are used by the firmware"
filed_from: "[SM85CPU core](../../crates/top-sm85/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4422 — Opcode forms not established

- **Question** — What are the operand layouts of the SM85CPU opcode forms that the community notes leave unfinished?
- **Why it matters** — The core cannot run firmware until every form decodes.
- **What the references say** — The homebrew opcode notes mark as unfinished: `1A` and `1B` (one-operand instructions through a register), `2A` and `2B` and `80..8F` (BBC and BBS operands and branch target), `2D` and `3D` (an unexplained name), `3E` and `3F` (indirect JMP and CALL), `4E` and `4F` (the bit-transfer and bit-logic group). They print `A8` and `A9` as BCLR against the row pattern, name the register byte of `68..6F` inconsistently, and do not describe bits 7..6 of the operand byte of `10..17`. Whether `59..5B` and `F2..F7` trap is not stated. The Sharp data book lists the mnemonics and gives no encodings.
- **How it could be settled** — The SM8500 series instruction manual, or a research read of the reference emulator.
- **Current implementation choice** — These forms are `Evidence::Open` in the table and `Sm85::step` returns `Step::Unsupported` for them without changing the core.
