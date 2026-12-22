---
system: gb
component: "TAC and timer write strobes"
question: "Which CGB and AGB samples emit a TAC glitch when the enable bit changes, and how are CPU writes ordered against timer edges at sub-M-cycle resolution?"
impact: medium
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2043 — TAC and timer write strobes

- System — `gb`
- Impact — medium
- Source keys and contract — R-SYS #761, M-GB #742

## Question

Which CGB and AGB samples emit a TAC glitch when the enable bit changes, and how are CPU writes ordered against timer edges at sub-M-cycle resolution?

## Why it matters

Speed changes, short timer periods and IRQ-sensitive routines can hit DIV, TAC, TIMA, TMA or IF during a pending reload.

## What the references say

[R-SYS timer](../../crates/top-core/src/gb/timer.rs) notes 2–4 cite Pan Docs for the CGB gate placement and unit dependence. SameBoy applies the monochrome TAC rule to color and stages TMA ahead of the visible reload boundary (single-source (SameBoy)). Pan Docs describes cancellation of the pending IF request on a TIMA write, while SameBoy retains it. Mooneye supplies author-verified timer and reload probes at M-cycle resolution.

## How it could be settled

Sweep old and new TAC values across all relevant divider phases on several devices per revision. Record TIMA and IF separately for TIMA writes just before and during reload, and place the same probes on either side of the STOP switch boundary.

## Current implementation choice

Use the D1 TAC ordering pending a measured color matrix and use the Pan Docs overflow cancellation rule, with the board placing the write and reload in its M-cycle.
