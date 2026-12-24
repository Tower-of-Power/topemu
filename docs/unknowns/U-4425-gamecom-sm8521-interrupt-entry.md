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
- **What the references say** — The Sharp data book gives the sibling parts 16 two-byte vectors at `1000h..101Fh`, 14 maskable levels gated by the PS0 mask and two non-maskable sources, and says PC and then PS1 are pushed. MAME (commit `43299ee947b3`) gives the eight maskable sources of the SM8521 with their vectors and bits, clears I on entry and reads a vector high byte first. Its mask limits agree with the data book's table. It never raises the illegal-instruction interrupt, charges no cycles for an entry, and sets a request bit again when it accepts the interrupt. No source says which address is pushed for an illegal instruction, or whether the chip clears the request bit by itself.
- **How it could be settled** — The SM8521 datasheet.
- **Current implementation choice** — `top_sm8521::interrupt` holds the sources and the priority. `Sm85::interrupt` pushes PC and PS1, clears I and reads the vector high byte first. `Sm85::step` reports an illegal byte with the program counter on it and leaves the entry to the board.
