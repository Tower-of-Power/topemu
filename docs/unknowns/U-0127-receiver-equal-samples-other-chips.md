---
system: all
component: interrupt inputs
question: "Do other receivers need an equal-samples filter?"
impact: low
impact_note: model shape
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0127 — Do receivers other than the 68000 need an equal-samples input filter?

- System: `all`
- Component: interrupt inputs (SH-2 IRL, Z80 INT)
- Impact: **low** — model shape, not yet a known bug

## Question

Besides the 68000 /IPL, does any other receiver (SH-2 IRL — see U-0048 —, Z80 INT, sub-68000) filter its interrupt inputs by requiring equal consecutive samples?

## Why it matters

Interrupt acceptance timing on the 68000 (main and Mega CD sub-CPU) and other receivers; the receiving-record model of ADR-0002 r4 §6 needs it to be exact.

## What the references say

ADR-0002 r4 §14 (open); SH-2 IRL noise filter is U-0048 (`unknown`).

## How it could be settled

Hitachi SH7604 manual interrupt-controller timing; otherwise a 32X self-measuring ROM pulsing interrupt lines for 1..N clocks.

## Current implementation choice

Only the 68000 uses `Filter::EqualSamples`; others use `Direct` or `Stages(d)` per their spec.
