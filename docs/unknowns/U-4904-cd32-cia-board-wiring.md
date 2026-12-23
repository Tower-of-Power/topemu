---
system: cd32
component: "CIA ports on the console board"
question: "Which CIA port bits are wired on the CD32 board, and are both interface adapters discrete 8520 parts or partly inside Akiko?"
impact: medium
impact_note: "controller fire lines, overlay, audio filter line, keyboard serial path"
filed_from: "[8520 specification](../../crates/top-cia8520/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4904 — CIA wiring on the CD32 board

- **Question** — On the computers, CIA-A port A carries the ROM overlay, the power LED and audio filter line, floppy status inputs and the two fire lines, and CIA-B carries serial handshake and floppy control. The console has no floppy drive, no parallel port and a different serial connector. Which bits are wired, which float or are tied, and whether the two units are discrete parts or implemented inside Akiko, is not established.
- **Why it matters** — The pad protocol drives a fire line as a clock, the boot depends on the overlay bit, and software reads the unused inputs.
- **What the references say** — The Amiga Hardware Reference Manual, chapter 8 and appendix F, gives the wiring of the computers (official, for other boards). Secondary sources say Akiko absorbs glue that the computers kept in discrete parts, including timers and the game ports, without a bit-level description.
- **How it could be settled** — The CD32 service manual schematics (documentation class), or a research-only pass over the reference emulator's CD32 board model (plan ticket R-7).
- **Current implementation choice** — `crates/top-cia8520` models one generic 8520; no board wiring exists yet.
