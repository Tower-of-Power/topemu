---
system: cdi
component: "SCC68070 timing"
question: "At which clock inside an instruction's total time does each bus cycle occur?"
impact: medium
impact_note: "races between the processor and the video chip or the CD interface"
filed_from: "[SCC68070 timing](../../crates/top-scc68070/src/timing.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4601 — Position of bus cycles inside an instruction

## Question

At which clock inside an instruction's total time does each bus cycle occur?

## Why it matters

The video chip gives the processor one DRAM access per 16 chip clocks while it is fetching, so
the wait added to an instruction depends on when its accesses fall. A register write seen by the
video chip one line early or late changes the picture.

## What the references say

Philips Semiconductors, *SCC68070 Product specification*, April 1993, Tables 11–23 give one
clock total per instruction and addressing mode, and state that a bus cycle takes 4 clocks
(official). No bus-cycle-level sequence is published, and no micro-program description was
found.

The same tables print the number of read and write cycles of each entry. An instruction that
changes the flow is printed with one instruction fetch fewer than the MC68000 makes: `RTS` has
three reads and `JMP (An)` one. The transcription is `docs/specs/cdi/scc68070-clocks.tsv`.

## Current behaviour

The profile `Cpu<Scc68070>` in `top-m68000` takes the printed totals and keeps the MC68000's order
of bus cycles. Its header says where the internal clocks fall, which is a guess in every
instruction. `RTS` and `JMP (An)` run one clock longer than printed, because the MC68000 makes
one more fetch (`crates/top-m68000/scc68070.long.txt`). The printed clocks and the printed
cycles agree with each other there, so the chip must make that fetch later or not at all.

The profile makes these choices where the chip does something else:

- The format word is the last write of the short frame, after the PC and SR.
- The long frame starts with the same four writes and goes on upward from the special status word.
- `RTE` reads the format word first, spends two idles on it (one in a long frame), then reads SR and the PC.
- For a long frame `RTE` reads the special status word next, then the words above it, and SR and
  the PC last.
- A format error stacks the address of the `RTE`, and leaves the refused frame on the stack.
- `RTE` looks only at the four format bits. The bits that the manual gives as zero (11, 10, 1 and
  0) are not checked, and the vector number is not used.
- The PC in a short frame is the one the MC68000 stacks for the same exception. The manual does
  not give it for each exception.
- `CLR` to memory does the prefetch and then the write, low word first, as the MC68000 does after
  its read.

## How to resolve

Logic capture of the address strobe on a real player running a known instruction sequence.
