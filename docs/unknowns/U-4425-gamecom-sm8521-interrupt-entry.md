---
system: gamecom
component: "SM8521 interrupts"
question: "What are the interrupt sources, vector order and priorities of the SM8521, and what exactly does the core do on entry?"
impact: high
impact_note: "the firmware is interrupt-driven"
filed_from: "[SM85CPU core](../../crates/top-sm85/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4425 — Interrupt sources and entry on the SM8521

- **Question** — What are the interrupt sources, vector order and priorities of the SM8521, and what exactly does the core do on entry?
- **Why it matters** — The machine cannot dispatch an interrupt to the right handler without the table.
- **What the references say** — The Sharp data book gives the sibling parts 16 two-byte vectors at `1000h..101Fh`, 14 maskable levels gated by the PS0 mask and two non-maskable sources (watchdog and illegal instruction), and says PC and then PS1 are pushed. Its mask table has two rows printed with the same code. The SM8521 has different peripherals and its table was not read. Not stated anywhere read: whether I is cleared on entry, the byte order of a vector, and which address is pushed for an illegal instruction.
- **How it could be settled** — The SM8521 datasheet, or a research read of the reference emulator.
- **Current implementation choice** — `Sm85::interrupt` takes a vector index from the board, pushes PC and PS1, clears I and reads the vector high byte first. `Sm85::step` reports an illegal byte with the program counter on it and leaves the entry to the board.
