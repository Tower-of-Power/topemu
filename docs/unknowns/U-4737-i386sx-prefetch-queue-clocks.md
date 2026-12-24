---
system: marty
component: "CPU"
question: "At which clocks does the 80386SX fetch and decode code, and does an instruction wait for the end of its own write to memory?"
impact: medium
impact_note: "decides how the speed of code depends on the wait states of its memory"
filed_from: "[top-i386](../../crates/top-i386/src/prefetch.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4737 — clocks of the 80386SX prefetch queue

**Question** — At which clocks does the 80386SX fetch and decode code, and does an instruction wait for the end of its own write to memory?

**Why it matters** — Most of the time of a program on this console goes into waiting for memory. When a fetch, a read and a write get the bus decides how much of it one instruction hides from the next.

**What the references say** — The SX data sheet (240187-008) gives the size of the queue (16 bytes), the unit of a fetch (a word), the priority of data over code, and the `m` of a transfer: one clock for each component of the next instruction. It has no clocks for the start of a fetch, the way of a byte through the decoder, or the refill behind `IRET` and an interrupt. The bus traces of the `SingleStepTests/80386` vectors, from a 386EX, show all of these (`single-source (SingleStepTests)`), but that part fetches doublewords in two cycles, and some of its counts differ from the sheet: `ADD [m], r` takes 8 clocks and not 7, and a split doubleword 4 more and not 2.

**How it could be settled** — A bus trace of an 80386SX. The timed loops of `fmtowns-tests` (`single-source (FMT)`) limit the answer: without wait states the model gives 2.5% less than the shortest accepted time for `NOP`, and 7.5% less for a move between registers. With the waits of the board (U-4761), all loops are inside the accepted times, but those waits were fitted with this model, so this does not prove the clocks.

**Current implementation choice** — The clocks of the 386EX with fetches of single words, and the counts of the SX sheet:

- Fetches follow each other while the queue has room for a word and no data cycle waits. A fetch that has begun ends first.
- A byte reaches the decoder three clocks after the end of its fetch. Each component then takes one clock.
- The first data cycle starts one clock after the instruction, or two if the address uses two registers. A read ends before the instruction does. A write to memory does not: the next instruction starts one clock after the first cycle of the write has.
- A transfer starts to fetch 5 clocks before the end of its count without the `m`, `IRET` 2 clocks. An entry into a handler fetches one word 10 clocks before its end and the rest from the last clock on. A task switch and a return to an outer level follow the rule of the entry, without a trace of either.
- Fetches do not walk page tables ahead of the decoder and stop at the limit of `CS`.
