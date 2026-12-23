---
system: cdi
component: "MCD212 control program"
question: "How many clocks does one ICA or DCA instruction take, and how many ICA instructions fit in the vertical retrace?"
impact: medium
impact_note: "long ICA lists and the DRAM slots left to the processor during retrace"
filed_from: "[MCD212 control program](../../crates/top-mcd212/src/program.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4621 — Clock cost of a control instruction

## Question

How many clocks does one ICA or DCA instruction take, and how many ICA instructions fit in the
vertical retrace?

## Why it matters

The ICA has no length limit except time. A title with a long ICA (a full colour table is 256
instructions) depends on how many instructions run before the first active line. The cost also
decides how much DRAM time the processor loses during retrace.

## What the references say

Motorola, *MCD212 Video Decoder and System Controller*, MCD212/D rev 0, 1995, §5.4 states the
DCA count per line (16 at 30 MHz, 8 at 28 MHz) and gives one worked example for the ICA whose
arithmetic does not match the per-instruction figure printed beside it (official, internally
inconsistent). The DRAM slot rule in §4.2 (four words per 11-clock video slot) suggests one
instruction per two words fetched, which would be two instructions per slot (inferred, not
confirmed).

## Current behaviour

No limit is applied: the caller of `Mcd212::execute` decides how many instructions to run. The
ICA walker ticket must choose a limit and cite this unknown.

## How to resolve

Count on hardware how many colour entries an ICA can load before the first visible line; compare
with the reference emulator.
