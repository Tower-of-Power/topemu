---
system: md
component: 68000 / interrupt input
question: "Where in the clock period the 68000 samples /IPL"
impact: medium
impact_note: "two-sample rule known, edge unknown"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0126 — Where in the clock period the 68000 samples /IPL

- System: `md`
- Component: 68000 / interrupt input
- Impact: **medium** — two-sample rule known, edge unknown

## Question

At which clock edge (and phase within the bus cycle) does the 68000 sample the /IPL pins? The spec gives the two-equal-samples rule but not the edge.

## Why it matters

Interrupt acceptance timing on the 68000 (main and Mega CD sub-CPU) and other receivers; the receiving-record model of ADR-0002 r4 §6 needs it to be exact.

## What the references say

crates/top-m68000/src/engine.rs §6.3 (two-sample rule, `consensus`); edge not stated — `unknown`. Raised in docs/adr/0002-timebase-and-scheduling.md r4 §14.

## How it could be settled

FX68K HDL timing of the IPL synchroniser (document first); then a self-measuring ROM sweeping VDP interrupt assertion against instruction boundaries (HV counter) and logging acceptance to save RAM.

## Current implementation choice

Sample at the edge implied by the `EqualSamples` filter on the receiver's clock (ADR-0002 r4 §6), tagged `single-source`.
