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

`frame::LongFrame` carries the internal words as opaque values supplied by the engine, which
will store what it needs to rerun the cycle. `SSW_RW` is defined as a bit position only.

## How to resolve

A test program on a real player that provokes a bus error on a read and on a write and dumps the
frame; otherwise the reference emulator's layout as the contract.
