---
system: marty
component: "CPU"
question: "Which way does the translation cache of the 80386SX replace, when exactly does the processor update the accessed and dirty bits, and which address does CR2 get for an operand in two pages?"
impact: low
impact_note: "visible to an operating system that changes page tables without a flush or counts page use, and in bus timing"
filed_from: "[top-i386](../../crates/top-i386/src/translate.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4733 — details of page translation

**Question** — Which way does the translation cache of the 80386SX replace, when exactly does the processor update the accessed and dirty bits, and which address does CR2 get for an operand in two pages?

**Why it matters** — The replacement decides how long a stale translation survives and how many bus cycles a program spends in table walks. The rest is visible to a page fault handler.

**What the references say** — The 80386 Programmer's Reference Manual (1986) and the SX data sheet (240187-008) give the size, the four ways and the flush through `CR3`, but no replacement rule and no word on a change of `PG`. The data sheet (p. 35) sets the accessed bit of the directory entry before it looks at the present bit of the table entry, and leaves open what happens to the bits of a page whose rights refuse the access. The self-checking image `barotto/test386.asm` (revision `cfd052d`, stage 11h), which was written for emulators, wants that bit clear after any page fault. Its stage 1Ah wants `ENTER` to fault when the page of the final stack pointer refuses a write, as the manual of the later processors says, but neither gives the width of that check or says whether it sets the dirty bit. Both keep the bus locked during an update and do not say how wide it is. `CR2` gets "the linear address used in the access" (section 9.8.14).

**How it could be settled** — A test program on an 80386SX that fills one set with five pages, changes a table entry and reads which of the pages still have the old translation; the test registers show the entries directly. The same program refuses a write by the rights of the page and reads the table entry, and places an operand across two absent pages and reads `CR2`. It also ends an `ENTER` on a clean page and on the last byte before an absent one. A logic analyser shows the width of the updates.

**Current implementation choice** — The ways of a set are filled in turn. A change of `PG` keeps the entries. A refused access changes only the accessed bit of the directory entry. The first write to a cached page reads the tables again. An update is one byte wide. The page of the first byte is checked first, and a fault in the second page gives the address of its first byte. `ENTER`, `PUSHA` and `POPA` check the pages of all their slots before the first transfer. `ENTER` also checks one byte at the final stack pointer for a write, which sets the dirty bit of that page.
