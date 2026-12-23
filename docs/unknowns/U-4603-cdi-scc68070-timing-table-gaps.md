---
system: cdi
component: "SCC68070 timing"
question: "What are the `DIVS` times below the documented maximum, the correct time of the one irregular `MOVE` entry, and the bus error exception time?"
impact: low
impact_note: "cycle totals of rarely timed instructions"
filed_from: "[SCC68070 timing](../../crates/top-scc68070/src/timing.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4603 — Gaps and irregular entries in the time table

## Question

What are the `DIVS` times below the documented maximum, the correct time of the one irregular
`MOVE` entry, and the bus error exception time?

## Why it matters

The totals feed the scheduler. A constant error on a rare instruction shifts everything after it
by a few clocks.

## What the references say

Philips Semiconductors, *SCC68070 Product specification*, April 1993, Tables 11–23: `DIVS` is
given as 169 + EA maximum; `MOVE.W -(An),-(An)` is printed as 22 where the pattern of its row
gives 21; address error is 158 clocks and bus error is not listed separately (official,
incomplete).

## Current behaviour

`timing::DIVS_MAX` holds the maximum. The other two are not encoded.

## How to resolve

Timer-based measurement on a real player; or the reference emulator's table.
