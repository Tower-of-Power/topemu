---
system: gamecom
component: "SM8521 interrupts"
question: "What does the SM8521 core do on interrupt entry (cycles, clearing I, request auto-clear and illegal-instruction PC)?"
impact: low
impact_note: "the firmware is interrupt-driven"
filed_from: "[SM85CPU core](../../crates/top-sm85/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4425 — Interrupt entry details on the SM8521

- **Question** — What does the SM8521 core do on interrupt entry (cycles, clearing I, request auto-clear and illegal-instruction PC)? (The sources, vectors, priorities and vector byte order are settled below.)
- **Why it matters** — Wrong entry timing, interrupt masking, request clearing or trap return address breaks interrupt-driven firmware and exception handlers.
- **What the references say** — Sharp's SM8521 data sheet (pp. 20, 23 to 26) gives eight maskable sources, their vectors (explicitly `(Upper)` at the even address and `(Lower)` at the odd address in Fig. 9-1, p. 20), their enable and request bits and the levels of the PS0 mask (p. 24; note p. 11 and SM8504/SM8506 p. 16 repeat `111` twice), two vectors that cannot be masked, and the start at `1020h`. PC and then PS1 are pushed. The illegal-instruction trap shares its vector with the NMI pin. MAME (commit `43299ee947b3`) clears I on entry, reads a vector high byte first, charges no cycles for an entry, and sets a request bit again when it accepts the interrupt. No source says how long an entry takes, which address is pushed for an illegal instruction, or whether the chip clears the request bit by itself.
- **How it could be settled** — The SM8500 series instruction manual, or a test program on a console.
- **Current implementation choice** — `top_sm8521::interrupt` holds the sources and the priority. `Sm85::interrupt` pushes PC and PS1, clears I and reads the vector high byte first. `Sm85::step` reports an illegal byte with the program counter on it and leaves the entry to the board.
