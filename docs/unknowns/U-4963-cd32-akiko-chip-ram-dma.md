---
system: cd32
component: "Akiko DMA"
question: "How does Akiko get its accesses to Chip RAM: does it take the place of the processor, and does it ever win against the Blitter?"
impact: medium
impact_note: "processor and Blitter speed while a disc is read"
filed_from: "[ADR-0057](../adr/0057-amiga-cd32-family.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4963 — How Akiko reaches Chip RAM

- **Question** — Akiko writes sectors, subcode and command replies to Chip RAM by itself. It is not established whether it becomes master of the processor's bus and so asks Alice for the processor's slots, how many slots it takes for each word, and what happens when the processor, the Blitter and Akiko ask together.
- **Why it matters** — The answer sets how much a program slows down while the disc is read, and in which order a buffer and the processor's reads of it are seen.
- **What the references say** — No document read so far describes it (unknown). WinUAE at commit `07491870b61a20a4b6febf977dacbc2bec25437e` (`akiko.cpp`) stores the data directly, without a slot, so it gives no answer.
- **How it could be settled** — Ticket R-2: the service manual schematics show which bus Akiko is on. A program that counts colour clocks with the Copper during a sector transfer measures the cost.
- **Current implementation choice** — ADR-0057 §4: Akiko asks for the processor's kind of slot and goes before the processor. Marked `choice`; no code exists yet.
