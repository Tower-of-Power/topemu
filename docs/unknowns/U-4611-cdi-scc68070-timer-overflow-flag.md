---
system: cdi
component: "SCC68070 timers"
question: "When does T1 or T2 reset its own overflow flag in event-count mode?"
impact: low
impact_note: "event counting is not known to be used by players"
filed_from: "[SCC68070 timers](../../crates/top-scc68070/src/timer.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4611 — Overflow flag of T1 and T2

## Question

When does T1 or T2 reset its own overflow flag in event-count mode?

## Why it matters

Software that polls the flag late could miss an overflow.

## What the references say

Philips Semiconductors, *SCC68070 Product specification*, April 1993, Table 68 says that the
timer resets the flag in event-count mode only and gives no moment. The text above the table says
that the timer never resets a status bit (both official, contradictory). CeDImu at commit
`8e49f99d1473341ff76c6afee2f11c935ed17ceb`, `src/CDI/cores/SCC68070/Peripherals.cpp:119-120`,
clears it at the next count that does not overflow (low).

## Current behaviour

`timer::Timer` clears the flag only when software writes 1 to it.

## How to resolve

A test program on a real player with a signal on the timer pin.
