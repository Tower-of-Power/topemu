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

- **Question** — What do the opcodes `2D` and `3D` do, and what is the operand layout of the forms the community notes leave unfinished?
- **Why it matters** — The core cannot run firmware until every form in use decodes.
- **What the references say** — The homebrew opcode notes leave unfinished: `1A`, `1B`, `2A`, `2B`, `3E`, `3F`, `4E`, `4F`, `80..8F`. They print `A8` and `A9` as BCLR against the row pattern and name the register byte of `68..6F` inconsistently. MAME (commit `43299ee947b3`) executes all of these, and gives `5A` as a compare and `5B` as a move between memory through a register and an immediate. It logs `2D` and `3D` as unknown, with a guess at a name. It treats `59` and `F2..F7` as two-cycle no-operations, while the Sharp data book says an illegal instruction raises a non-maskable interrupt. For three of the four modes of `5B` it follows one pointer more than for the fourth, and says that only that fourth mode is used by software.
- **How it could be settled** — The SM8500 series instruction manual, or a test program on a console.
- **Current implementation choice** — The MAME layouts are used and marked `Evidence::Reference`. All modes of `5B` follow one pointer, like every other instruction. `59` and `F2..F7` trap, as the data book says. `2D` and `3D` stay `Evidence::Open`, and `Sm85::step` returns `Step::Unsupported` for them without changing the core. It does the same where an operand byte sets mode bits that no source explains: bits 7..6 in `10..17`, `1A`, `1B` and `3C`, and bit 7 in `3E`, `3F` and `4E`.
