---
system: ngp
component: "TLCS-900/H queue refill"
question: "Which states overlap instruction fetch, data beats and redirects?"
impact: high
impact_note: "changes execution speed and self-modifying code"
---
# U-1300 — TLCS-900/H queue refill

## Question

Which states overlap instruction fetch, data beats and redirects?

## Why it matters

Missing a speculative fetch changes timing and can expose a newly written opcode too early.

## What the references say

Official CPU900H pp.1–2,30–38 give capacity, beat timing and conditional target fetch. Appendix B gives totals. ares [8] refills with spare clocks and MAME [10] eagerly reads ahead. Neither establishes the internal schedule, including MULA read order.

Numbers refer to the [CPU spec and pinned references](../../crates/top-tlcs900/src/lib.rs).

## How it could be settled

Trace code and data selects for aligned and odd loops containing NOP, MULA, LDX, LDAR, a taken branch and stores into the next four code bytes. Sweep waits and compare old versus new instruction execution.

## Current implementation choice

CPU2 (#329). The first opcode miss adds a full beat. Charge later demand reads against the next internal window of the same instruction before offering speculative refill (§8). This is a reproducible ordering convention. Treat any physical trace comparison as provisional.

## Debugger interaction

A debugger PC poke empties the queue like a taken jump, and a write over queued code bytes patches the queue in place (`docs/debug-mutation.md` §4.3). Both are design choices. Neither claims that hardware refills this way. A physical trace that settles the refill schedule also settles whether a store into the next four code bytes is seen, and the patch rule would then change.
