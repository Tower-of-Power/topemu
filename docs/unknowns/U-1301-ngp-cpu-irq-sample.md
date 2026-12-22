---
system: ngp
component: "TLCS-900/H interrupt sampling"
question: "Which edge selects a pending interrupt, especially at RETI and vector acknowledge?"
impact: high
impact_note: changes nesting and interrupt latency
---
# U-1301 — TLCS-900/H interrupt sampling

## Question

Which edge selects a pending interrupt, especially at RETI and vector acknowledge?

## Why it matters

An early poll can skip the first instruction after RETI or select a different interrupt handler.

## What the references say

Official CPU900H p.6 makes EI immediate. Figure 7.7 is illustrative. TMP95C061 pp.11,22 describe handler deferral and a request-clear race. MAME [10] delays both EI and RETI by one instruction. ares [8,9] polls at instruction boundaries.

Numbers refer to the [CPU spec and pinned references](../../crates/top-tlcs900/src/lib.rs).

## How it could be settled

Phase sweep an interrupt across EI, RETI, a long wait and a pending-bit clear. Put distinguishable stores before and after each boundary. Check the return PC, selected handler and first handler instruction executed.

## Current implementation choice

CPU2 (#329). Use §8 final-state sampling, apply retiring IFF, allow immediate acceptance after RETI (single-source ares), and leave vector resolution to the controller.
