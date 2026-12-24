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
DCA count per line (16 at 30 MHz, 8 at 28 MHz) and gives one worked example for the ICA: 22 lines
of 1920 periods make 2640 fetches, which is one longword per 16 periods. The sentence that opens
the example speaks of five periods per access instead (official, inconsistent). The DRAM slot rule
in §4.2 (four words per video slot, one slot per channel in 32 periods) also gives one longword
per 16 periods (inferred). MAME at commit `6d6de13e5f38`, `src/mame/philips/mcd212.cpp:314`,
allows 120 instructions per retrace line and channel, the same number at 1920 periods.

## Current behaviour

Each channel runs one ICA instruction per 16 periods of every retrace line: 120 per line at 1920
periods, 112 at 1792 (`beam::CLK_PER_ICA_INSTRUCTION`). The instructions of a line act together at
its start. Other traffic does not slow them down.

## How to resolve

Count on hardware how many colour entries an ICA can load before the first visible line; compare
with the reference emulator.
