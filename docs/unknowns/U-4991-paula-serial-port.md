---
system: cd32
component: "Paula serial port"
question: "How many clocks after its cause does a serial interrupt show, and what do the pin and the receiver do without a proper stop bit?"
impact: low
impact_note: "only for software that counts clocks or uses the port in an unusual way"
filed_from: "[Paula serial port](../../crates/top-paula/src/serial.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4991 — Serial interrupt time and words without a stop bit

- **Question** — How many colour clocks after the last sample does `RBF` show in `INTREQ`, and how many after the move to the shift register does `TBE`? Which level has the output after a word of zero, which has no stop bit? Does the receiver start again at once when the stop bit reads low, or does it wait for an edge? What is in bit 9 of `SERDATR` when 8 data bits are received?
- **Why it matters** — Software that uses the port as a timer or sends a break can read the pin. A few clocks on an interrupt are seen only by a program that counts them.
- **What the references say** — The Hardware Reference Manual asks for a stop bit and gives no result without one (official). vAmiga, at the revision of the [reference note](../research/cd32/references.md), starts the next word at once after a low stop bit, raises `RBF` at the last sample and `TBE` two clocks after the move. WinUAE raises `RBF` nine clocks after it in its accurate mode, `TBE` after one, and has the pin high after any word and sets only bit 8 for 8 data bits.
- **How it could be settled** — A test program on a console with the output connected to the input.
- **Current implementation choice** — `PaulaState` shows both interrupts one clock after their cause, as those of the audio channels; for `RBF` no source has this number. `Serial` returns the output to high after the last bit, waits for a falling edge before the next word, and leaves bit 9 clear for 8 data bits.
