---
system: cdi
component: "SCC68070 exception frame"
question: "What do the three internal words of the 17-word bus error frame hold, and what is the polarity of the read/write bit of the special status word?"
impact: medium
impact_note: "handlers that inspect or rebuild a bus error frame"
filed_from: "[SCC68070 frames](../../crates/top-scc68070/src/frame.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4600 — Long frame internal words and read/write polarity

## Question

What do the three internal words of the 17-word bus error frame hold, and what is the polarity
of the read/write bit of the special status word?

## Why it matters

The operating system's bus error handler may read the special status word to decide between a
rerun and a skip, and a rerun consumes the internal words. A frame built with wrong internals
works only while nobody modifies it.

## What the references say

Philips Semiconductors, *SCC68070 Product specification*, April 1993, Fig. 14 names the frame
fields and marks three words as internal information; Table 4 lists the special status word bits
without stating which level of `RW` means read (official, incomplete).

## Current behaviour

The profile `Cpu<Scc68070>` in `top-m68000` stacks the frame. The three internal words are 0, and
`RW` is 1 for a read, the polarity of the MC68010. The table in
`crates/top-m68000/src/scc68070/fault.rs` gives the contents of every word.

`RTE` through a long frame:

- With `RR` set it pops the 17 words and continues at the stacked PC. The chip would finish the
  interrupted instruction instead. The stacked PC is the prefetch position, which is not always
  the next instruction, so this is right only for a handler that stores a PC of its own.
- With `RR` clear it does not rerun the cycle. It raises a format error (vector 14) and leaves the
  frame on the stack.

Both need the state of the interrupted instruction (P4 of the design). That work starts when a
CD-i program is seen to return this way.

## How to resolve

A test program on a real player that provokes a bus error on a read and on a write and dumps the
frame; otherwise the reference emulator's layout as the contract.
