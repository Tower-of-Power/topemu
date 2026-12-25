---
system: cd32
component: "68EC020 decoder"
question: "What does the processor do when a reserved bit of a second instruction word is set?"
impact: low
impact_note: "only software errors or protection code would use them"
filed_from: "[68EC020 second words](../../crates/top-m68020/src/second.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4965 — Reserved bits of second instruction words

- **Question** — The second words of the long multiply and divide, the bit fields, `CAS`, `CAS2`, `CHK2`, `CMP2` and `MOVES` have bits that the manual draws as fixed zeros. Does the processor ignore a one there, or take the illegal instruction exception?
- **Why it matters** — An emulator has to do something, and a program with a wrong word may still run on the console.
- **What the references say** — M68000 Family Programmer's Reference Manual, the instruction formats: zeros, with no behaviour for ones (official). It states an exception only for a `MOVEC` code that names no control register.
- **How it could be settled** — A test program on real hardware that sets each bit, or a processor tester that was compared with hardware (ticket T-1).
- **Current implementation choice** — The bits are ignored.
