---
system: arcade
component: "YMF278B port timing and IRQ phase"
question: "Which latches and reads work across NEW2 changes, how long do BUSY and LD persist and when does the first timer tick land?"
impact: high
filed_from: "[Psikyo SH-2 research](../research/psikyo-sh2/README.md) (issue #5275)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6520 — YMF278B port timing and IRQ phase

## Question

Which latches and reads work across NEW2 changes, how long do BUSY and LD persist and when
does the first timer tick land?

## Why it matters

The SH-2 can poll faster than an MSX host and can observe status while both timers run.

## What the references say

Single-source alternatives. O:1681–1888 models a shared address and 13 output intervals
for load. B:10–39,70–107,139–212 separates selects, uses 10,000 clocks and models faster
memory access. FM:1565–1589 adjusts the first B interval. E:50–63 agrees on nominal
periods only.

[Source keys and pinned revisions](../research/psikyo-sh2/README.md#references). The hardware answer is unknown.

## How it could be settled

Drive a real chip with a programmable bus master. Interleave FM and wave selects around
NEW2, sample all ports after each clock offset, and measure IRQ relative to timer starts,
masks and resets at several divider phases.

## Current implementation choice

`crates/top-ymf278b` keeps separate FM and wavetable latches. Reads work in every mode and
writes to the wavetable part need NEW2. The first status read after NEW2 is first set
reports it once. BUSY and LD follow B, and the first B interval follows FM. Notes 1 to 4 of
the crate header list every value, and each has its own test.
