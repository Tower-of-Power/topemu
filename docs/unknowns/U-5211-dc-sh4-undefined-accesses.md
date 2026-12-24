---
system: dc
component: "SH-4 address map"
question: "What do accesses do that the SH7750 manual does not define: reserved addresses, wrong sizes, reads of the store queues, fetches from P4?"
impact: low
impact_note: "programs that make such an access by mistake"
filed_from: "[SH-4 chip](../../crates/top-sh7750/src/chip.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5211 — SH-4: accesses that the manual does not define

- **Question** — What do these accesses do? (a) A register with another size than its own. (b) A reserved P4 address, or one with no register. (c) External area 7 without the TLB. (d) A read of the store queue area, or a write of 1 or 2 bytes there. (e) An instruction fetch from P4 in privileged mode, or from a TLB page in area 7. (f) `7C000000`–`7FFFFFFF` while the operand cache has no RAM.
- **Why it matters** — A program that does it by mistake works on the console in one of these ways.
- **What the references say** — SH7750 hardware manual (R01UH0456EJ0702) (*official*): each register has one access size; operation is not guaranteed in reserved areas (§3.1.4); area 7 must not be used (§13); the store queues take longwords and quadwords, and only the SH7750R can read them, at another address (§4.7); fetches from P4 are prohibited (figure 3.11), but no exception is named.
- **How it could be settled** — A test program on a console.
- **Current implementation choice** — `top_sh7750::chip` reads zero and drops writes where nothing is defined. A narrow access to a register uses the bytes of its place, with zeros in the others on a write; a wide one has zeros above. A fetch gives the word zero, which is an illegal instruction. The addresses of (f) are translated or go out like the rest of P0.
