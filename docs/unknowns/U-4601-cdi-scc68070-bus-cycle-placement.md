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

The machine starts with the MC68000's times and bus sequence. The clock totals of the chip are
item P6 of the `top-scc68070` header, for a processor profile in `top-m68000`.

## How to resolve

Logic capture of the address strobe on a real player running a known instruction sequence.
